//! Async application services. GPUI owns the UI thread; Tokio owns Matrix
//! and media I/O. No access token or encryption key is sent to a view.
use crate::i18n::t;
use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use sion_matrix::{
    CoeurMatrix, DetailsSalon, EtatConnexion, EtatVerification, FilSalon, Frappe, LecturesSalon,
    Meme, Salon, Son,
};

use crate::config::{self, Preferences, SystemVault};
#[cfg(test)]
mod tests;

#[derive(Clone, Debug)]
pub enum Query {
    Account,
    Devices,
    Security,
    Members,
    Boards,
    Directory,
    Discover,
    Admin,
    AdminStats,
    AdminHealth,
    AdminRooms,
    AdminAccounts,
    SpaceHierarchy,
    Ignored,
    Versions,
    Participant,
    Models,
    Conservation,
}

#[derive(Clone, Debug)]
pub enum Mutation {
    DeleteAccount,
    Join,
    Leave,
    CreateRoom,
    CreateSpace,
    DirectMessage,
    RenameRoom,
    RoomTopic,
    RoomAccess,
    Invite,
    Kick,
    VoiceKick,
    Poke,
    Ban,
    Unban,
    Power,
    ProfileName,
    Password,
    RemoveDevice,
    Verify,
    ConfirmSas,
    RejectSas,
    CancelVerify,
    Recover,
    InitializeEncryption,
    ConfirmQr,
    PreferEmojis,
    PublishImport,
    RecoveryKey,
    Ignore,
    Unignore,
    Poll,
    Vote,
    EndPoll,
    AdminCommand,
    AdminAccount,
    AdminDeleteRoom,
    BoardInitialize,
    EditSound,
    EditMeme,
    DeleteBoardEntry,
    SpaceAttach,
    SpaceDetach,
    ConservationPreview,
    ConservationSave,
}

pub enum Action {
    ChatVideo { id: u64, owner: String, step: crate::chat_video::Step },
    CancelChatVideo(u64),
    PickAttachments {
        request: u64,
        room: String,
    },
    PrepareAttachment {
        room: String,
        file: crate::composer::DraftFile,
        clipboard: Option<gpui::Image>,
    },
    DiscardAttachment(crate::composer::DraftFile),
    SendDraft(crate::composer_backend::DraftBatch),
    CancelMessage(u64),
    ReadMessage {
        request: u64,
        room: String,
        event: String,
    },
    CancelAdmin(u64),
    CancelMedia(u64),
    LinkPreview(String),
    CueSource(String),
    CueUrl {
        id: u64,
        key: String,
        url: String,
        gain: f32,
    },
    CuePreview(String),
    AudioTestSpeaker,
    LoadProfile,
    ThemeFile(Option<Value>),
    PickPanelBackground(String),
    DiscardImport(PathBuf),
    CancelOperation(u64),
    MediaImport {
        id: u64,
        stage: String,
        fields: Value,
        board: Option<String>,
    },
    LoginQr {
        id: u64,
        password: String,
    },
    VerificationQr {
        id: u64,
        payload: String,
    },
    Restore,
    Login {
        server: String,
        username: String,
        password: String,
        token: Option<String>,
        register: bool,
    },
    Logout,
    Select(String),
    MemberDetails(String),
    More(String),
    Pins(String),
    Transcripts(String),
    Send {
        room: String,
        text: String,
        reply: Option<String>,
        edit: Option<String>,
        transaction: String,
    },
    TestSound {
        request: u64,
        url: String,
        gain: f32,
    },
    SendGif {
        room: String,
        url: String,
    },
    React {
        room: String,
        event: String,
        emoji: String,
    },
    Delete {
        room: String,
        event: String,
    },
    Pin {
        room: String,
        event: String,
    },
    Typing {
        room: String,
        active: bool,
    },
    Query {
        id: u64,
        kind: Query,
        room: String,
        term: String,
    },
    Mutate {
        id: u64,
        kind: Mutation,
        room: String,
        target: String,
        fields: Value,
    },
    ProfileAvatar,
    ProfileBanner(bool),
    PickTranscriptionModel,
    PickCameraBackground,
    Shortcuts(Preferences),
    SaveMedia {
        url: String,
        name: String,
    },
    OpenMedia {
        request: u64,
        url: String,
        name: String,
    },
    Native {
        id: u64,
        command: String,
        fields: Value,
    },
}

pub enum Event {
    ChatVideo { id: u64, result: Result<crate::chat_video::Imported, String> },
    ChatVideoProgress { id: u64, phase: &'static str, percent: u64 },
    AttachmentsSelected {
        request: u64,
        room: String,
        paths: Vec<PathBuf>,
    },
    AttachmentPrepared {
        room: String,
        id: String,
        result: Result<crate::composer_backend::PreparedFile, String>,
    },
    AttachmentSent {
        request: u64,
        room: String,
        id: String,
        caption: bool,
    },
    DraftFinished {
        request: u64,
        room: String,
        result: Result<(), String>,
    },
    MessageRead {
        request: u64,
        room: String,
        event: String,
        result: Result<Option<sion_matrix::Message>, String>,
    },
    PinsFailed {
        room: String,
        message: String,
    },
    PlayerFailed {
        id: u64,
        message: String,
    },
    InlinePreview {
        session: u64,
        request: u64,
        position: u64,
        image: Option<Arc<gpui::RenderImage>>,
    },
    ServerNavigation(Option<sion_matrix::NavigationAdministration>),
    AccountBanner(Option<String>),
    AsrInstalled {
        preset: String,
        path: Option<String>,
    },
    LinkPreview {
        url: String,
        preview: Option<crate::links::Preview>,
    },
    ToolPath {
        tool: String,
        path: String,
    },
    CueImported {
        key: String,
        settings: crate::config::CueSettings,
    },
    BoardTested {
        request: u64,
        result: Result<(), String>,
    },
    Gifs {
        request: u64,
        result: Result<Vec<crate::gifs::Gif>, String>,
    },
    Profile {
        user: String,
        name: String,
        avatar: Option<String>,
    },
    ThemeImported(Value),
    PanelBackgroundPicked {
        scope: String,
        path: String,
    },
    BackgroundLoaded {
        key: String,
        image: Option<Arc<gpui::RenderImage>>,
        player: Option<Arc<crate::media::Player>>,
    },
    Qr {
        id: u64,
        user: String,
        image: Arc<gpui::RenderImage>,
        expires_at: Option<i64>,
    },
    Notification {
        target: crate::notifications::Target,
        reply: Option<String>,
    },
    Connection(EtatConnexion),
    Rooms(Vec<Salon>),
    HistoryLoaded {
        room: String,
        error: Option<String>,
    },
    Timeline(FilSalon),
    Typing(Frappe),
    Receipts(LecturesSalon),
    Pins {
        room: String,
        pins: Vec<sion_matrix::ResumeEpingle>,
    },
    Sion(sion_matrix::EvenementSion),
    TranscriptHistory {
        room: String,
        events: Vec<sion_matrix::EvenementSion>,
    },
    Trust(EtatVerification),
    Details {
        room: String,
        details: Result<DetailsSalon, String>,
    },
    Boards {
        board: Option<String>,
        sounds: Vec<Son>,
        memes: Vec<Meme>,
        can_upload: bool,
    },
    Completed {
        id: u64,
        data: Value,
    },
    Failed {
        id: Option<u64>,
        message: String,
    },
    Sent {
        room: String,
        transaction: String,
        event: String,
    },
    SendFailed {
        room: String,
        transaction: String,
        message: String,
    },
    Notice(String),
    Preferences(Preferences),
    TranscriptionModel(String),
    TtsEngine(String),
    CameraBackground(String),
    Shortcut {
        generation: u64,
        action: String,
        pressed: bool,
    },
    ShortcutsActive(u64, bool),
    Progress {
        id: u64,
        operation: String,
        percent: u64,
    },
    OpenFile {
        request: u64,
        path: PathBuf,
        name: String,
    },
    MediaFailed {
        request: u64,
        message: String,
    },
    PlayerOpened {
        request: u64,
        player: Arc<crate::media::Player>,
    },
    PlayerTick(u64),
    PreviewImage {
        request: u64,
        image: Arc<gpui::RenderImage>,
        name: String,
        path: PathBuf,
    },
    Image {
        url: String,
        image: Option<Arc<gpui::RenderImage>>,
    },
    #[cfg(feature = "native-voice")]
    Voice(crate::voice::VoiceEvent),
}

pub struct Backend {
    pub core: Arc<CoeurMatrix>,
    pub runtime: Arc<crate::runtime::Runtime>,
    pub directory: PathBuf,
    pub diagnostic: Arc<crate::diagnostic::Diagnostic>,
    pub(crate) media_cache: tokio::sync::RwLock<()>,
    media_cancellations:
        std::sync::Mutex<std::collections::HashMap<u64, tokio::sync::oneshot::Sender<()>>>,
    message_fetches: tokio::sync::Semaphore,
    pin_fetches: tokio::sync::Semaphore,
    pub(crate) draft_reads: tokio::sync::Semaphore,
    pub(crate) draft_sends: tokio::sync::Semaphore,
    pub(crate) chat_video_cancellations: std::sync::Mutex<std::collections::HashMap<u64, tokio::sync::oneshot::Sender<()>>>,
    draft_cancellations:
        std::sync::Mutex<std::collections::HashMap<u64, tokio::sync::oneshot::Sender<()>>>,
    pin_refreshes: std::sync::Mutex<std::collections::HashMap<String, bool>>,
    message_cancellations:
        std::sync::Mutex<std::collections::HashMap<u64, tokio::sync::oneshot::Sender<()>>>,
    admin_cancellations:
        std::sync::Mutex<std::collections::HashMap<u64, tokio::sync::oneshot::Sender<()>>>,
    pub events: async_channel::Sender<Event>,
    authentication: Arc<tokio::sync::Mutex<()>>,
    room_requests: crate::room_requests::RoomRequests,
    pub(crate) image_fetches: Arc<tokio::sync::Semaphore>,
    preferences: std::sync::Mutex<(u64, Preferences)>,
    preference_write: tokio::sync::Mutex<()>,
    pub notifications: crate::notifications::Service,
    #[cfg(feature = "native-voice")]
    pub voice: Arc<crate::voice::VoiceService>,
}

impl Backend {
    pub(crate) fn preferences_snapshot(&self) -> Preferences {
        self.preferences
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .1
            .clone()
    }
    pub fn new(
        directory: PathBuf,
        preferences: &Preferences,
    ) -> Result<(Arc<Self>, async_channel::Receiver<Event>)> {
        let vault = SystemVault::new(&directory);
        Self::with_vault(directory, preferences, vault)
    }

    pub(crate) fn with_vault(
        directory: PathBuf,
        preferences: &Preferences,
        vault: Arc<dyn sion_matrix::Coffre>,
    ) -> Result<(Arc<Self>, async_channel::Receiver<Event>)> {
        crate::tools::configure(preferences);
        crate::tools::configure_directory(&directory);
        let runtime = Arc::new(crate::runtime::Runtime::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .thread_name("sion-io")
                .enable_all()
                .build()?,
        ));
        let (events, receiver) = async_channel::bounded(256);
        let core = Arc::new(CoeurMatrix::nouveau(
            directory.join("matrix"),
            "Sion GPUI",
            vault,
        ));
        let backend = Arc::new(Self {
            #[cfg(feature = "native-voice")]
            voice: crate::voice::VoiceService::new(
                core.clone(),
                events.clone(),
                runtime.clone(),
                preferences.clone(),
                directory.clone(),
            ),
            core,
            runtime,
            diagnostic: Arc::new(crate::diagnostic::Diagnostic::new(&directory)?),
            media_cache: Default::default(),
            media_cancellations: Default::default(),
            admin_cancellations: Default::default(),
            message_cancellations: Default::default(),
            message_fetches: tokio::sync::Semaphore::new(2),
            pin_fetches: tokio::sync::Semaphore::new(2),
            draft_reads: tokio::sync::Semaphore::new(2),
            draft_sends: tokio::sync::Semaphore::new(1),
            draft_cancellations: Default::default(),
            chat_video_cancellations: Default::default(),
            pin_refreshes: Default::default(),
            directory,
            events,
            authentication: Arc::new(tokio::sync::Mutex::new(())),
            room_requests: Default::default(),
            image_fetches: Arc::new(tokio::sync::Semaphore::new(4)),
            preferences: std::sync::Mutex::new((0, preferences.clone())),
            preference_write: tokio::sync::Mutex::new(()),
            notifications: Default::default(),
        });
        backend.watch();
        if preferences.global_shortcuts {
            crate::shortcuts::configure(
                &backend.runtime,
                backend.events.clone(),
                true,
                crate::shortcuts::bindings(preferences),
            );
        }
        Ok((backend, receiver))
    }

    fn watch(self: &Arc<Self>) {
        let mut connection = self.core.etat();
        let tx = self.events.clone();
        let core = self.core.clone();
        self.runtime.spawn(async move {
            let mut navigation: Option<tokio::task::JoinHandle<()>> = None;
            let mut session = None;
            loop {
                let state = connection.borrow_and_update().clone();
                let next = match &state {
                    EtatConnexion::Connecte {
                        utilisateur,
                        appareil,
                    } => Some((utilisateur.clone(), appareil.clone())),
                    EtatConnexion::Deconnecte => None,
                    _ => session.clone(),
                };
                if tx.send(Event::Connection(state)).await.is_err() {
                    break;
                }
                if next != session {
                    if let Some(task) = navigation.take() {
                        task.abort();
                    }
                    session = next;
                    if session.is_some() {
                        let core = core.clone();
                        let events = tx.clone();
                        navigation = Some(tokio::spawn(async move {
                            let Ok(mut status) = core.observer_administration().await else {
                                return;
                            };
                            loop {
                                let value = status.borrow_and_update().clone();
                                if events.send(Event::ServerNavigation(value)).await.is_err()
                                    || status.changed().await.is_err()
                                {
                                    break;
                                }
                            }
                        }));
                    }
                }
                if connection.changed().await.is_err() {
                    break;
                }
            }
            if let Some(task) = navigation {
                task.abort();
            }
        });
        let mut rooms = self.core.salons();
        let tx = self.events.clone();
        self.runtime.spawn(async move {
            loop {
                let event = Event::Rooms(rooms.borrow_and_update().clone());
                if tx.send(event).await.is_err() || rooms.changed().await.is_err() {
                    break;
                }
            }
        });
        let mut timeline = self.core.messages();
        let tx = self.events.clone();
        let core = self.core.clone();
        self.runtime.spawn(async move {
            loop {
                match timeline.recv().await {
                    Ok(timeline) => {
                        if tx.send(Event::Timeline(timeline)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        for timeline in core.fils_actuels() {
                            if tx.send(Event::Timeline(timeline)).await.is_err() {
                                return;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let mut trust = self.core.verification();
        let tx = self.events.clone();
        self.runtime.spawn(async move {
            loop {
                let event = Event::Trust(trust.borrow_and_update().clone());
                if tx.send(event).await.is_err() || trust.changed().await.is_err() {
                    break;
                }
            }
        });
        let mut typing = self.core.frappes();
        let tx = self.events.clone();
        self.runtime.spawn(async move {
            loop {
                match typing.recv().await {
                    Ok(value) => {
                        if tx.send(Event::Typing(value)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
        let mut receipts = self.core.lectures();
        let tx = self.events.clone();
        self.runtime.spawn(async move {
            loop {
                match receipts.recv().await {
                    Ok(value) => {
                        if tx.send(Event::Receipts(value)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
        let mut events = self.core.evenements_sion();
        let tx = self.events.clone();
        #[cfg(feature = "native-voice")]
        let voice = Arc::downgrade(&self.voice);
        self.runtime.spawn(async move {
            loop {
                match events.recv().await {
                    Ok(event) => {
                        #[cfg(feature = "native-voice")]
                        if event.type_ == "com.sion.transcript.session" {
                            if let Some(voice) = voice.upgrade() {
                                voice.dispatch(crate::voice::VoiceCommand::TranscriptSession(
                                    event.clone(),
                                ));
                            }
                        }
                        if tx.send(Event::Sion(event)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
    }

    pub fn dispatch(self: &Arc<Self>, action: Action) {
        if let Action::CancelChatVideo(id) = &action {
            self.chat_video_cancellations.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
            sion_inference::cancel_media(format!("gpui-chat-video-{id}"));
            return;
        }
        if matches!(&action, Action::Logout) { self.cancel_chat_videos(); }
        if let Action::ChatVideo { id, owner, step } = action {
            let (cancel, mut receive) = tokio::sync::oneshot::channel();
            self.chat_video_cancellations.lock().unwrap_or_else(|e| e.into_inner()).insert(id, cancel);
            let backend = self.clone();
            self.runtime.spawn(async move {
                tokio::select! {
                    biased;
                    _ = &mut receive => {},
                    result = backend.chat_video(id, owner, step) => {
                        if let Err(error) = result { let _ = backend.events.send(Event::ChatVideo { id, result: Err(error.to_string()) }).await; }
                    }
                }
                backend.chat_video_cancellations.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            });
            return;
        }
        if let Action::Pins(room) = &action {
            let room = room.clone();
            let mut pending = self.pin_refreshes.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(dirty) = pending.get_mut(&room) {
                *dirty = true;
                return;
            }
            pending.insert(room.clone(), false);
            drop(pending);
            let backend = self.clone();
            self.runtime.spawn(async move {
                loop {
                    let _ = backend.execute(Action::Pins(room.clone())).await;
                    // Changes arriving during a read need one fresh read. Check
                    // and release ownership under the same lock as dispatch,
                    // so an update cannot be lost at completion.
                    let again = {
                        let mut pending = backend
                            .pin_refreshes
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if pending.get(&room) == Some(&true) {
                            pending.insert(room.clone(), false);
                            true
                        } else {
                            pending.remove(&room);
                            false
                        }
                    };
                    if !again {
                        break;
                    }
                }
            });
            return;
        }
        if let Action::CancelMessage(id) = &action {
            if let Some(cancel) = self
                .message_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id)
            {
                let _ = cancel.send(());
            }
            return;
        }
        if let Action::CancelAdmin(id) = &action {
            if let Some(cancel) = self
                .admin_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id)
            {
                let _ = cancel.send(());
            }
            return;
        }
        if let Action::CancelMedia(id) = &action {
            if let Some(cancel) = self
                .media_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id)
            {
                let _ = cancel.send(());
            }
            return;
        }
        if matches!(&action, Action::Logout) {
            self.draft_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            self.message_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            self.admin_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            self.media_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
        }
        let admin_request = match &action {
            Action::Query {
                id,
                kind:
                    Query::AdminAccounts | Query::AdminStats | Query::AdminHealth | Query::AdminRooms,
                ..
            } => Some(*id),
            _ => None,
        };
        let message_request = match &action {
            Action::ReadMessage { request, .. } => Some(*request),
            _ => None,
        };
        let draft_request = match &action {
            Action::SendDraft(batch) => Some(batch.request),
            _ => None,
        };
        let cancellation = if let Some(id) = draft_request {
            let (cancel, receive) = tokio::sync::oneshot::channel();
            self.draft_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, cancel);
            Some(receive)
        } else if let Some(id) = message_request {
            let (cancel, receive) = tokio::sync::oneshot::channel();
            self.message_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, cancel);
            Some(receive)
        } else if let Some(id) = admin_request {
            let (cancel, receive) = tokio::sync::oneshot::channel();
            self.admin_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, cancel);
            Some(receive)
        } else if let Action::OpenMedia { request, .. } = &action {
            let (cancel, receive) = tokio::sync::oneshot::channel();
            self.media_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(*request, cancel);
            Some(receive)
        } else {
            None
        };
        let request = match &action {
            Action::Select(room) | Action::More(room) => {
                let kind = if matches!(&action, Action::More(_)) {
                    "history"
                } else {
                    "details"
                };
                let Some(permit) = self.room_requests.start(kind, room) else {
                    return;
                };
                Some(permit)
            }
            _ => None,
        };
        let backend = self.clone();
        self.runtime.spawn(async move {
            let _request = request;
            let media_request = match &action {
                Action::OpenMedia { request, .. } => Some(*request),
                _ => None,
            };
            let id = match &action {
                Action::CueUrl { id, .. }
                | Action::Query { id, .. }
                | Action::LoginQr { id, .. }
                | Action::VerificationQr { id, .. }
                | Action::MediaImport { id, .. }
                | Action::Mutate { id, .. }
                | Action::Native { id, .. } => Some(*id),
                _ => None,
            };
            let result = if let Some(mut cancel) = cancellation {
                // If a cache/network wait and cancellation become ready together,
                // cancellation must win before execute can publish a late file.
                tokio::select! {
                    biased;
                    _ = &mut cancel => Ok(()),
                    result = backend.execute(action) => result,
                }
            } else {
                backend.execute(action).await
            };
            if let Some(request) = media_request {
                backend
                    .media_cancellations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&request);
            }
            if let Some(id) = admin_request {
                backend
                    .admin_cancellations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            }
            if let Some(id) = message_request {
                backend
                    .message_cancellations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            }
            if let Some(id) = draft_request {
                backend
                    .draft_cancellations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            }
            if let Err(error) = result {
                let _ = backend
                    .events
                    .send(if let Some(request) = media_request {
                        Event::MediaFailed {
                            request,
                            message: error.to_string(),
                        }
                    } else {
                        Event::Failed {
                            id,
                            message: error.to_string(),
                        }
                    })
                    .await;
            }
        });
    }

    async fn execute(&self, action: Action) -> Result<()> {
        match action {
            Action::PickAttachments { request, room } => {
                let paths = rfd::AsyncFileDialog::new()
                    .set_title(t("gpui.ui.attach_files"))
                    .pick_files()
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|f| f.path().to_path_buf())
                    .collect();
                self.events
                    .send(Event::AttachmentsSelected {
                        request,
                        room,
                        paths,
                    })
                    .await?;
            }
            Action::PrepareAttachment {
                room,
                file,
                clipboard,
            } => {
                let id = file.id.clone();
                let result = self
                    .prepare_draft_file(file, clipboard)
                    .await
                    .map_err(|e| e.to_string());
                self.events
                    .send(Event::AttachmentPrepared { room, id, result })
                    .await?;
            }
            Action::DiscardAttachment(file) => self.discard_draft_file(&file).await,
            Action::ChatVideo { .. } | Action::CancelChatVideo(_) => unreachable!(),
            Action::SendDraft(batch) => {
                let result = self.send_draft(&batch).await.map_err(|e| e.to_string());
                self.events
                    .send(Event::DraftFinished {
                        request: batch.request,
                        room: batch.room,
                        result,
                    })
                    .await?;
            }
            Action::CancelMessage(_) => {}
            Action::ReadMessage {
                request,
                room,
                event,
            } => {
                let _permit = self.message_fetches.acquire().await?;
                // Cancellation can arrive after select polls its first branch
                // but before the semaphore becomes ready on another thread.
                // Check ownership at the I/O boundary as well as in select.
                if !self
                    .message_cancellations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains_key(&request)
                {
                    return Ok(());
                }
                let result = self
                    .core
                    .message(&room, &event)
                    .await
                    .map_err(|e| e.to_string());
                if !self
                    .message_cancellations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains_key(&request)
                {
                    return Ok(());
                }
                self.events
                    .send(Event::MessageRead {
                        request,
                        room,
                        event,
                        result,
                    })
                    .await?;
            }
            Action::CancelAdmin(_) => {}
            Action::CancelMedia(_) => {}
            Action::LinkPreview(url) => {
                static FETCHES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
                let _permit = FETCHES.acquire().await?;
                let preview = tokio::time::timeout(std::time::Duration::from_secs(10), async {
                    let client = self.core.client().await?;
                    let raw = client.media().get_media_preview(&url, None).await.ok()??;
                    if raw.get().len() > 512 * 1024 {
                        return None;
                    }
                    crate::links::parse(&serde_json::from_str::<Value>(raw.get()).ok()?)
                })
                .await
                .ok()
                .flatten();
                self.events
                    .send(Event::LinkPreview { url, preview })
                    .await?;
            }
            Action::CueSource(key) => self.cue_source(key).await?,
            Action::CueUrl { id, key, url, gain } => {
                self.cue_url(key, url, gain).await?;
                self.events
                    .send(Event::Completed {
                        id,
                        data: Value::Null,
                    })
                    .await?;
            }
            Action::CuePreview(key) => self.preview_cue(&key)?,
            Action::AudioTestSpeaker => self.test_speaker().await?,
            Action::LoadProfile => self.publish_profile().await?,
            Action::ThemeFile(data) => self.theme_file(data).await?,
            Action::PickPanelBackground(scope) => self.pick_panel_background(scope).await?,
            Action::DiscardImport(path) => self.discard_import(&path).await,
            Action::CancelOperation(id) => {
                let request = format!("gpui-native-{id}");
                sion_inference::cancel_media(request.clone());
                sion_inference::tts::cancel_tts_generation(request.clone());
                sion_inference::summarize::cancel_summary_generation(request);
            }
            Action::MediaImport {
                id,
                stage,
                fields,
                board,
            } => self.media_import(id, &stage, fields, board).await?,
            Action::LoginQr { id, password } => {
                let _guard = self.authentication.lock().await;
                let (token, lifetime) = self.core.jeton_connexion(&password).await?;
                let client = self
                    .core
                    .client()
                    .await
                    .context(t("gpui.ui.no_active_session"))?;
                let user = client
                    .user_id()
                    .context(t("gpui.ui.id_unavailable"))?
                    .to_string();
                let mut url = reqwest::Url::parse("sion://connexion")?;
                url.query_pairs_mut().extend_pairs([
                    ("v", "1"),
                    ("s", client.homeserver().as_str()),
                    ("u", &user),
                    ("t", &token),
                ]);
                let payload = url.as_str().as_bytes().to_vec();
                let image =
                    tokio::task::spawn_blocking(move || crate::qr::image(&payload)).await??;
                let expires_at = chrono::Utc::now()
                    .timestamp_millis()
                    .saturating_add(lifetime.min(10 * 60 * 1000) as i64);
                self.events
                    .send(Event::Qr {
                        id,
                        user,
                        image,
                        expires_at: Some(expires_at),
                    })
                    .await?;
            }
            Action::VerificationQr { id, payload } => {
                use base64::Engine;
                let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
                let image = tokio::task::spawn_blocking(move || crate::qr::image(&bytes)).await??;
                let user = self
                    .core
                    .client()
                    .await
                    .context(t("gpui.ui.no_active_session"))?
                    .user_id()
                    .context(t("gpui.ui.id_unavailable"))?
                    .to_string();
                self.events
                    .send(Event::Qr {
                        id,
                        user,
                        image,
                        expires_at: None,
                    })
                    .await?;
            }
            Action::Shortcuts(preferences) => crate::shortcuts::configure(
                &self.runtime,
                self.events.clone(),
                preferences.global_shortcuts,
                crate::shortcuts::bindings(&preferences),
            ),
            Action::Native {
                id,
                command,
                fields,
            } => {
                if command.starts_with("settings-") {
                    self.local_setting(id, &command, fields).await?;
                    return Ok(());
                }
                #[cfg(feature = "local-inference")]
                {
                    self.native_inference(id, &command, fields).await?;
                }
                #[cfg(not(feature = "local-inference"))]
                {
                    let _ = (id, command, fields);
                    anyhow::bail!(t("gpui.ui.local_tools_are_not_included_in_this_build"));
                }
            }
            Action::Restore => {
                let _guard = self.authentication.lock().await;
                self.core.reprendre().await?;
            }
            Action::Login {
                server,
                username,
                password,
                token,
                register,
            } => {
                let _guard = self.authentication.lock().await;
                if register {
                    self.core
                        .inscrire(&server, &username, &password, token.as_deref(), None)
                        .await?;
                } else {
                    self.core.connecter(&server, &username, &password).await?;
                }
            }
            Action::Logout => {
                let _guard = self.authentication.lock().await;
                #[cfg(feature = "native-voice")]
                self.voice.leave().await;
                self.core.deconnecter().await?;
            }
            Action::MemberDetails(room) => {
                let details = self
                    .core
                    .details_salon(&room)
                    .await
                    .map_err(|e| e.to_string());
                self.events.send(Event::Details { room, details }).await?;
            }
            Action::Select(room) => {
                let details = self
                    .core
                    .details_salon(&room)
                    .await
                    .map_err(|e| e.to_string());
                self.events
                    .send(Event::Details {
                        room: room.clone(),
                        details,
                    })
                    .await?;
                self.core.marquer_lu(&room).await?;
            }
            Action::More(room) => {
                let error = self
                    .core
                    .charger_historique(&room)
                    .await
                    .err()
                    .map(|e| e.to_string());
                self.events
                    .send(Event::HistoryLoaded { room, error })
                    .await?;
            }
            Action::Pins(room) => {
                let _permit = self.pin_fetches.acquire().await?;
                let result = self.core.epingles(&room).await;
                self.events
                    .send(match result {
                        Ok(pins) => Event::Pins { room, pins },
                        Err(e) => Event::PinsFailed {
                            room,
                            message: e.to_string(),
                        },
                    })
                    .await?;
            }
            Action::Transcripts(room) => {
                let events = self
                    .core
                    .historique_filtre(
                        &room,
                        &[
                            "com.sion.transcript".into(),
                            "com.sion.transcript.session".into(),
                        ],
                    )
                    .await?;
                self.events
                    .send(Event::TranscriptHistory { room, events })
                    .await?;
            }
            Action::Send {
                room,
                text,
                reply,
                edit,
                transaction,
            } => {
                let result = if let Some(event) = edit {
                    self.core.editer(&room, &event, &text).await
                } else if let Some(event) = reply {
                    self.core
                        .repondre_transaction(&room, &event, &text, Some(&transaction))
                        .await
                } else {
                    self.core
                        .envoyer_texte_transaction(&room, &text, Some(&transaction))
                        .await
                };
                let event = match result {
                    Ok(event) => Event::Sent {
                        room,
                        transaction,
                        event,
                    },
                    Err(error) => Event::SendFailed {
                        room,
                        transaction,
                        message: error.to_string(),
                    },
                };
                self.events.send(event).await?;
            }
            Action::TestSound { request, url, gain } => {
                // Local listening preview only. No Sion/Matrix playback event
                // and no microphone injection is sent to the voice channel.
                let result = async {
                    let path = self.cached_media(&url, "preview-sound.audio").await?;
                    crate::media::play_clip(path, gain, self.events.clone()).await
                }
                .await
                .map_err(|e: anyhow::Error| e.to_string());
                self.events
                    .send(Event::BoardTested { request, result })
                    .await?;
            }
            Action::SendGif { room, url } => {
                self.send_gif(&room, &url).await?;
            }
            Action::React { room, event, emoji } => {
                self.core.reagir(&room, &event, &emoji).await?;
            }
            Action::Delete { room, event } => {
                self.core.supprimer(&room, &event).await?;
            }
            Action::Pin { room, event } => {
                self.core.epingler(&room, &event).await?;
            }
            Action::Typing { room, active } => {
                self.core.ecrire(&room, active).await?;
            }
            Action::Query {
                id,
                kind,
                room,
                term,
            } => {
                let data = self.query(kind, &room, &term).await?;
                self.events.send(Event::Completed { id, data }).await?;
            }
            Action::Mutate {
                id,
                kind,
                room,
                target,
                fields,
            } => {
                let data = self.mutate(kind, &room, &target, fields).await?;
                self.events.send(Event::Completed { id, data }).await?;
            }
            Action::ProfileBanner(clear) => {
                let image = if clear {
                    None
                } else {
                    let Some(file) = rfd::AsyncFileDialog::new()
                        .add_filter("Image", &["png", "jpg", "jpeg", "webp"])
                        .pick_file()
                        .await
                    else {
                        return Ok(());
                    };
                    anyhow::ensure!(
                        tokio::fs::metadata(file.path()).await?.len() <= 20 * 1024 * 1024,
                        t("gpui.ui.media_too_large")
                    );
                    let bytes = file.read().await;
                    let format = image::guess_format(&bytes)?;
                    Some((bytes, format.to_mime_type().to_owned()))
                };
                let banner = self.core.changer_banniere(image).await?;
                self.events.send(Event::AccountBanner(banner)).await?;
            }
            Action::ProfileAvatar => {
                if let Some(file) = rfd::AsyncFileDialog::new()
                    .add_filter("Image", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                    .await
                {
                    let mime = mime_guess::from_path(file.path())
                        .first_or_octet_stream()
                        .to_string();
                    self.core.changer_avatar(file.read().await, &mime).await?;
                    self.publish_profile().await?;
                    self.notice(t("gpui.ui.profile_picture_updated")).await;
                }
            }
            Action::PickTranscriptionModel => {
                if let Some(file) = rfd::AsyncFileDialog::new()
                    .set_title(t("gpui.ui.choose_a_gguf_asr_model"))
                    .add_filter(t("gpui.ui.transcription_model"), &["gguf"])
                    .pick_file()
                    .await
                {
                    self.events
                        .send(Event::TranscriptionModel(
                            file.path().to_string_lossy().into(),
                        ))
                        .await?;
                }
            }
            Action::PickCameraBackground => {
                #[cfg(feature = "native-voice")]
                if let Some(file) = rfd::AsyncFileDialog::new()
                    .set_title(t("gpui.ui.choose_a_camera_background"))
                    .add_filter(
                        t("gpui.ui.image_or_gif"),
                        &["png", "jpg", "jpeg", "webp", "gif"],
                    )
                    .pick_file()
                    .await
                {
                    anyhow::ensure!(
                        tokio::fs::metadata(file.path()).await?.len() <= 40 * 1024 * 1024,
                        t("gpui.ui.the_background_must_be_smaller_than_40_mib")
                    );
                    let bytes = file.read().await;
                    let extension = file
                        .path()
                        .extension()
                        .unwrap_or_default()
                        .to_string_lossy();
                    let path = self.directory.join("camera-backgrounds").join(format!(
                        "{}.{}",
                        uuid::Uuid::new_v4(),
                        extension
                    ));
                    config::private_write(&path, &bytes)?;
                    let checked = path.clone();
                    tokio::task::spawn_blocking(move || {
                        sion_camera_effects::validate_background(&checked)
                    })
                    .await?
                    .map_err(anyhow::Error::msg)?;
                    self.events
                        .send(Event::CameraBackground(path.to_string_lossy().into()))
                        .await?;
                }
            }
            Action::SaveMedia { url, name } => {
                if let Some(file) = rfd::AsyncFileDialog::new()
                    .set_file_name(&name)
                    .save_file()
                    .await
                {
                    let bytes = if let Some(local) = url.strip_prefix("local:") {
                        let path = PathBuf::from(local).canonicalize()?;
                        anyhow::ensure!(
                            path.starts_with(self.directory.canonicalize()?),
                            t("gpui.ui.this_file_does_not_belong_to_this_profile")
                        );
                        tokio::fs::read(path).await?
                    } else {
                        self.media(&url).await?
                    };
                    file.write(&bytes).await?;
                    self.notice(t("gpui.ui.file_saved")).await;
                }
            }
            Action::OpenMedia { request, url, name } => {
                let path = self.cached_media(&url, &name).await?;
                self.events
                    .send(Event::OpenFile {
                        request,
                        path,
                        name,
                    })
                    .await?;
            }
        }
        Ok(())
    }

    async fn publish_profile(&self) -> Result<()> {
        let client = self
            .core
            .client()
            .await
            .context(t("gpui.ui.no_active_session"))?;
        let user = client
            .user_id()
            .context(t("gpui.ui.id_unavailable"))?
            .to_string();
        let name = self
            .core
            .nom_utilisateur(&user)
            .await?
            .unwrap_or_else(|| user.clone());
        let avatar = self.core.avatar_utilisateur(&user).await?;
        self.events
            .send(Event::Profile { user, name, avatar })
            .await?;
        Ok(())
    }
    async fn notice(&self, message: &str) {
        let _ = self.events.send(Event::Notice(message.into())).await;
    }

    async fn query(&self, kind: Query, room: &str, term: &str) -> Result<Value> {
        Ok(match kind {
            Query::Account => {
                let user = self
                    .core
                    .client()
                    .await
                    .and_then(|c| c.user_id().map(ToString::to_string))
                    .unwrap_or_default();
                let (banner, ignored, admins) = tokio::join!(
                    self.core.banniere(&user),
                    self.core.ignores(),
                    self.core.admins_serveur()
                );
                json!({"banner":banner.unwrap_or_default(),"ignored_count":ignored.unwrap_or_default().len(),"server_admin":admins.unwrap_or_default().contains(&user)})
            }
            Query::Devices => serde_json::to_value(self.core.appareils().await?)?,
            Query::Security => {
                json!({ "verified": self.core.appareil_verifie().await?, "needs_setup": self.core.a_besoin_amorcage().await?, "verification": self.core.verification_actuelle() })
            }
            Query::Members => serde_json::to_value(self.core.details_salon_complet(room).await?)?,
            Query::Boards => {
                self.load_boards((!room.is_empty()).then(|| room.to_owned()))
                    .await?;
                Value::Null
            }
            Query::Directory => {
                serde_json::to_value(self.core.rechercher_utilisateurs(term).await?)?
            }
            Query::Discover => {
                let client = self
                    .core
                    .client()
                    .await
                    .context(t("gpui.ui.no_active_session"))?;
                let response = client.public_rooms_filtered(Default::default()).await?;
                serde_json::to_value(response.chunk)?
            }
            Query::SpaceHierarchy => self.core.hierarchie_espace(room, None).await?,
            Query::Admin => {
                json!({ "admins": self.core.admins_serveur().await?, "admin_room": self.core.salon_admin().await? })
            }
            Query::AdminAccounts => self.admin_accounts(room).await?,
            Query::AdminStats => self.admin_stats().await?,
            Query::AdminHealth => self.admin_health().await?,
            Query::AdminRooms => self.admin_rooms().await?,
            Query::Ignored => serde_json::to_value(self.core.ignores().await?)?,
            Query::Versions => serde_json::to_value(self.core.versions_salon(room).await?)?,
            Query::Participant => {
                let (details, versions, common, ignored, admins) = tokio::join!(
                    self.core.details_salon(room),
                    self.core.versions_salon(room),
                    self.core.salons_en_commun(term),
                    self.core.ignores(),
                    self.core.admins_serveur(),
                );
                let details = details?;
                let me = self
                    .core
                    .client()
                    .await
                    .and_then(|c| c.user_id().map(ToString::to_string));
                let version = versions
                    .unwrap_or_default()
                    .into_iter()
                    .find(|v| v.user_id == term);
                let profile = self.core.banniere(term).await.ok().flatten();
                json!({
                    "power":details.membres.iter().find(|m| m.user_id == term).map(|m| m.power_level),
                    "my_power":details.moi,"version":version,"banner":profile,
                    "common":common.unwrap_or_default(),
                    "ignored":ignored.ok().map(|users| users.iter().any(|id| id == term)),
                    "server_admin":me.as_ref().is_some_and(|me| admins.unwrap_or_default().contains(me)),
                })
            }
            Query::Models => self.local_settings_status().await?,
            Query::Conservation => {
                json!({ "conservation": self.conservation(json!({ "action": "read", "scopeId": room })).await? })
            }
        })
    }

    async fn mutate(
        &self,
        kind: Mutation,
        room: &str,
        target: &str,
        fields: Value,
    ) -> Result<Value> {
        let text = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or_default();
        let flag = |key: &str| fields.get(key).and_then(Value::as_bool).unwrap_or(false);
        let board = (!room.is_empty()).then_some(room);
        let mut result = Value::Null;
        match kind {
            Mutation::AdminDeleteRoom => {
                anyhow::ensure!(flag("confirmed"), t("admin.actions.confirmDelete"));
                result = self.admin_delete_room(target).await?;
            }
            Mutation::AdminAccount => {
                result = self
                    .admin_account_action(target, text("action"), room)
                    .await?;
            }
            Mutation::PublishImport => self.publish_import(fields.clone()).await?,
            Mutation::Join => {
                result = json!({ "room": self.core.rejoindre_avec_via(target, vec![]).await? });
            }
            Mutation::Leave => self.core.quitter(room).await?,
            Mutation::CreateRoom => {
                result = json!({ "room": self.core.creer_salon_dans(text("name"), flag("voice"), flag("public"), flag("encrypted"), board, flag("library")).await? });
            }
            Mutation::CreateSpace => {
                result = json!({ "space": self.core.creer_espace(text("name"), text("topic"), flag("public")).await? });
            }
            Mutation::DirectMessage => {
                result = json!({ "room": self.core.mp_avec(target).await? });
            }
            Mutation::RenameRoom => self.core.renommer_salon(room, text("name")).await?,
            Mutation::RoomTopic => self.core.changer_sujet(room, text("topic")).await?,
            Mutation::RoomAccess => self.core.changer_regle_acces(room, flag("public")).await?,
            Mutation::Invite => self.core.inviter(room, target).await?,
            Mutation::Kick => {
                self.core
                    .expulser(room, target, Some(text("reason")))
                    .await?
            }
            Mutation::VoiceKick => {
                let details = self.core.details_salon(room).await?;
                let target_power = details
                    .membres
                    .iter()
                    .find(|m| m.user_id == target)
                    .map(|m| m.power_level)
                    .unwrap_or(100);
                anyhow::ensure!(
                    details.moi >= 50 && details.moi > target_power,
                    t("gpui.ui.insufficient_permissions_to_remove_this_participant")
                );
                let me = self
                    .core
                    .client()
                    .await
                    .and_then(|c| c.user_id().map(ToString::to_string))
                    .context(t("gpui.ui.no_active_session"))?;
                self.core
                    .envoyer_evenement(
                        room,
                        "com.sion.voice_kick",
                        json!({"kicked_user":target,"kicked_by":me,"reason":text("reason")}),
                    )
                    .await?;
            }
            Mutation::Poke => {
                let room = self.core.mp_avec(target).await?;
                self.core.poker(&room).await?;
            }
            Mutation::Ban => self.core.bannir(room, target, Some(text("reason"))).await?,
            Mutation::Unban => self.core.debannir(room, target).await?,
            Mutation::Power => {
                self.core
                    .changer_niveau(room, target, fields["level"].as_i64().unwrap_or_default())
                    .await?
            }
            Mutation::ProfileName => {
                self.core.changer_nom(text("name")).await?;
                self.publish_profile().await?;
            }
            Mutation::DeleteAccount => {
                self.core
                    .supprimer_compte(text("password"), fields["erase"].as_bool().unwrap_or(false))
                    .await?
            }
            Mutation::Password => {
                self.core
                    .changer_mot_de_passe(text("old"), text("new"))
                    .await?
            }
            Mutation::RemoveDevice => {
                self.core
                    .supprimer_appareil(target, text("password"))
                    .await?
            }
            Mutation::Verify => self.core.demarrer_verification().await?,
            Mutation::ConfirmSas => self.core.confirmer_emojis().await?,
            Mutation::ConfirmQr => self.core.verification_confirmer_qr().await?,
            Mutation::PreferEmojis => self.core.verification_emojis().await?,
            Mutation::RejectSas => self.core.refuser_emojis().await?,
            Mutation::CancelVerify => self.core.annuler_verification().await?,
            Mutation::Recover => {
                result = json!({ "restored": self.core.restaurer_par_cle(text("key")).await? });
            }
            Mutation::InitializeEncryption => {
                result = json!({ "key": self.core.amorcer(Some(text("password"))).await? });
            }
            Mutation::RecoveryKey => {
                result = json!({ "key": self.core.nouvelle_cle_recuperation().await? });
            }
            Mutation::Ignore => self.core.ignorer(target).await?,
            Mutation::Unignore => self.core.ne_plus_ignorer(target).await?,
            Mutation::Poll => {
                let options = text("answers")
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                anyhow::ensure!(
                    (2..=20).contains(&options.len()),
                    t("gpui.ui.the_poll_must_have_between_2_and_20_answers")
                );
                self.core
                    .creer_sondage(room, text("question"), &options, flag("secret"), 1, None)
                    .await?;
            }
            Mutation::Vote => {
                self.core
                    .voter(room, target, &[text("answer").to_owned()])
                    .await?;
            }
            Mutation::EndPoll => {
                self.core.clore_sondage(room, target).await?;
            }
            Mutation::AdminCommand => {
                result = json!({ "reply": self.core.commande_admin(text("command")).await? });
            }
            Mutation::BoardInitialize => {
                result = serde_json::to_value(self.core.creer_ou_synchroniser_soundboard().await?)?;
            }
            Mutation::EditSound => {
                self.core
                    .modifier_son_dans(
                        board,
                        target,
                        text("name"),
                        text("category"),
                        Some(text("emoji")),
                        text("gain")
                            .parse::<f64>()
                            .ok()
                            .filter(|g| g.is_finite())
                            .unwrap_or(1.)
                            .clamp(0., 3.),
                        None,
                        None,
                    )
                    .await?;
                self.load_boards(board.map(str::to_owned)).await?;
            }
            Mutation::EditMeme => {
                self.core
                    .modifier_meme_dans(
                        board,
                        target,
                        text("name"),
                        Some(text("emoji")),
                        Some(text("category")),
                    )
                    .await?;
                self.load_boards(board.map(str::to_owned)).await?;
            }
            Mutation::DeleteBoardEntry => {
                self.core
                    .supprimer_du_soundboard_dans(board, target)
                    .await?;
                self.load_boards(board.map(str::to_owned)).await?;
            }
            Mutation::SpaceAttach | Mutation::SpaceDetach => {
                let via = self
                    .core
                    .client()
                    .await
                    .context(t("gpui.ui.no_active_session"))?
                    .user_id()
                    .context(t("gpui.ui.user_unavailable"))?
                    .server_name()
                    .to_string();
                let content = if matches!(kind, Mutation::SpaceAttach) {
                    json!({ "via": [via], "suggested": true })
                } else {
                    json!({})
                };
                self.core
                    .envoyer_etat(room, "m.space.child", target, content)
                    .await?;
            }
            Mutation::ConservationPreview => {
                let preview = self.conservation(json!({ "action": "preview", "scopeId": room, "changes": fields["changes"] })).await?;
                result = json!({ "conservation_preview": preview, "changes": fields["changes"] });
            }
            Mutation::ConservationSave => {
                anyhow::ensure!(
                    !text("revision").is_empty(),
                    t("gpui.ui.a_retention_preview_is_required_before_saving")
                );
                self.conservation(json!({ "action": "save", "scopeId": room, "changes": fields["changes"], "revision": text("revision") })).await?;
            }
        }
        Ok(result)
    }

    async fn conservation(&self, body: Value) -> Result<Value> {
        let response = self
            .core
            .requete_admin(
                "POST",
                "/_continuwuity/sion/conservation/v1",
                Some(body),
                true,
            )
            .await?;
        anyhow::ensure!(
            (200..300).contains(&response.status),
            "Conservation : {} (HTTP {})",
            response.corps["error"]
                .as_str()
                .unwrap_or(t("gpui.ui.service_unavailable_or_access_denied")),
            response.status
        );
        Ok(response.corps)
    }

    pub async fn load_boards(&self, board: Option<String>) -> Result<()> {
        let legacy = if board.is_none() {
            self.core.salon_soundboard().await?
        } else {
            None
        };
        let can_upload = if let Some(room) = board.as_deref().or(legacy.as_deref()) {
            self.core.details_salon(room).await?.peut_ecrire
        } else {
            false
        };
        let (sounds, memes) = tokio::try_join!(
            self.core.sons_dans(board.as_deref()),
            self.core.memes_dans(board.as_deref())
        )?;
        self.events
            .send(Event::Boards {
                board,
                sounds,
                memes,
                can_upload,
            })
            .await?;
        Ok(())
    }

    pub async fn media(&self, url: &str) -> Result<Vec<u8>> {
        if url.starts_with("sion-media:") || url.contains("sion-media.localhost/") {
            let key = url
                .split_once("localhost/")
                .context(t("gpui.ui.invalid_sion_media_url"))?
                .1;
            let format = if url.contains("avatar=1") {
                sion_matrix::FormatMedia::Avatar
            } else if url.contains("vignette=1") {
                sion_matrix::FormatMedia::Vignette
            } else {
                sion_matrix::FormatMedia::Original
            };
            return Ok(self
                .core
                .media_format(key.split('?').next().unwrap_or(key), format)
                .await?);
        }
        if url.starts_with("mxc:") {
            let url = self
                .core
                .url_media(url)
                .context(t("gpui.ui.matrix_media_unavailable"))?;
            let key = url
                .split_once("localhost/")
                .context(t("gpui.ui.invalid_sion_media_url"))?
                .1;
            return Ok(self.core.media(key, false).await?);
        }
        anyhow::ensure!(
            url.starts_with("https://") || url.starts_with("http://"),
            t("gpui.ui.unsupported_media_address")
        );
        let mut response = reqwest::Client::new()
            .get(url)
            .send()
            .await?
            .error_for_status()?;
        anyhow::ensure!(
            response.content_length().unwrap_or(0) <= 100 * 1024 * 1024,
            t("gpui.ui.media_too_large")
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            anyhow::ensure!(
                bytes.len() + chunk.len() <= 100 * 1024 * 1024,
                t("gpui.ui.media_too_large")
            );
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    pub async fn cached_media(&self, url: &str, name: &str) -> Result<PathBuf> {
        let _cache = self.media_cache.read().await;
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        url.hash(&mut hasher);
        let safe_name: String = name
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
            .take(120)
            .collect();
        let path = self.directory.join("cache/media").join(format!(
            "{:016x}-{}",
            hasher.finish(),
            safe_name
        ));
        if !path.is_file() {
            let bytes = self.media(url).await?;
            config::private_write(&path, &bytes)?;
        }
        Ok(path)
    }

    pub fn request_sized_image(self: &Arc<Self>, url: String, max_side: u32) {
        let backend = self.clone();
        self.runtime.spawn(async move {
            let Ok(_permit) = backend.image_fetches.acquire().await else {
                return;
            };
            let bytes = async {
                if std::path::Path::new(&url).is_absolute() {
                    let path = backend.import_path(&url)?;
                    anyhow::ensure!(
                        tokio::fs::metadata(&path).await?.len()
                            <= sion_inference::meme_prepare::MAX_BYTES,
                        t("gpui.ui.media_too_large")
                    );
                    Ok(tokio::fs::read(path).await?)
                } else {
                    backend.media(&url).await
                }
            }
            .await;
            let image = match bytes {
                Ok(bytes) => {
                    tokio::task::spawn_blocking(move || crate::media::decode_image(bytes, max_side))
                        .await
                        .ok()
                        .and_then(Result::ok)
                }
                Err(error) => {
                    log::debug!("Image indisponible : {error}");
                    None
                }
            };
            let _ = backend.events.send(Event::Image { url, image }).await;
        });
    }

    pub fn shutdown(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        self.cancel_chat_videos();
        self.draft_cancellations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.events.close();
        let backend = self.clone();
        self.runtime.spawn(async move {
            crate::shortcuts::configure(
                &backend.runtime,
                backend.events.clone(),
                false,
                crate::shortcuts::bindings(&Preferences::default()),
            );
            backend.flush_preferences().await;
            let _ = tokio::task::spawn_blocking(sion_inference::shutdown).await;
            #[cfg(feature = "native-voice")]
            backend.voice.leave().await;
            backend.core.fermer().await;
        })
    }

    pub fn save_preferences(self: &Arc<Self>, preferences: &Preferences) {
        crate::tools::configure(preferences);
        let revision = {
            let mut pending = self
                .preferences
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            pending.0 += 1;
            pending.1 = preferences.clone();
            pending.0
        };
        let backend = self.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if backend
                .preferences
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .0
                == revision
            {
                backend.flush_preferences().await;
            }
        });
    }

    async fn flush_preferences(&self) {
        let _write = self.preference_write.lock().await;
        let preferences = self
            .preferences
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .1
            .clone();
        let directory = self.directory.clone();
        if let Err(error) = tokio::task::spawn_blocking(move || preferences.save(&directory))
            .await
            .unwrap_or_else(|error| Err(error.into()))
        {
            let _ = self.events.try_send(Event::Failed {
                id: None,
                message: crate::i18n::args(
                    "gpui.savePreferencesFailed",
                    &[("error", error.to_string())],
                ),
            });
        }
    }
}
