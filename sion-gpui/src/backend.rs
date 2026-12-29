//! Async application services. GPUI owns the UI thread; Tokio owns Matrix
//! and media I/O. No access token or encryption key is sent to a view.
use crate::i18n::t;
use crate::sync_ext::LockExt;
use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use sion_matrix::{
    CoeurMatrix, DetailsSalon, EtatConnexion, EtatVerification, FilSalon, Frappe, LecturesSalon,
    Meme, Salon, Son,
};

use crate::config::{self, Preferences, SystemVault};
mod espaces;
/// Same decoder as `Mutation::AddSpaceJoin`: the UI validates while typing
/// without copying the rules or contacting the link.
pub(crate) use espaces::{adresse_espace, AdresseEspace, LIEN_SION};

/// Name of this device in the list of the sessions of the account: "Sion Client
/// 2.1.0 — Desktop (Linux)".
fn device_name() -> String {
    format!("Sion Client {} — Desktop ({})", env!("CARGO_PKG_VERSION"), operating_system())
}

/// System, in the same format as the other Sion clients.
fn operating_system() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests;

/// Real picker, replaceable **only** under a graphical fixture: the rest of the
/// path (conversion, validation, promotion) stays the real backend.
async fn pick_camera_background_source() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("SION_GPUI_PREVIEW_CAMERA_BACKGROUND") {
        return Some(PathBuf::from(path));
    }
    rfd::AsyncFileDialog::new()
        .set_title(t("gpui.ui.choose_a_camera_background"))
        .add_filter(
            t("gpui.ui.image_gif_or_video"),
            &["png", "jpg", "jpeg", "webp", "gif", "mp4", "webm", "mov"],
        )
        .pick_file()
        .await
        .map(|file| file.path().to_owned())
}

#[derive(Clone, Debug)]
pub enum Query {
    Account,
    Devices,
    Security,
    Boards,
    Directory,
    Discover,
    Admin,
    AdminStats,
    AdminHealth,
    AdminRooms,
    AdminAccounts,
    /// Spaces where an account can be approved, with the rooms the approval can
    /// open in each.
    AdminAdmission,
    SpaceHierarchy,
    /// Details of a space: rights, members, invitations, library.
    SpaceOverview,
    /// State of the sound and meme library of a space.
    SpaceLibrary,
    /// Candidates for the first space: historical library, without a creation.
    AddSpaceOptions,
    Ignored,
    Participant,
    Models,
    Conservation,
    /// Light check of the suspension status of the known accounts.
    AdminRecheck,
    /// Suspension status of an account, for the menu of a member.
    AdminSuspension,
    /// Everything the "Room settings" window reads: rights, levels, members,
    /// bans, invitations, join rule, history, encryption, version of the room
    /// and versions of the clients.
    RoomSettings,
    /// Empty direct messages: only the conversations where the user is the last
    /// member, without a voice participant.
    CleanDms,
    /// People already met (direct messages, rooms, spaces), offered before any
    /// directory search.
    KnownPeople,
    /// Where an invitation link (`term`) leads: room, space and membership,
    /// without joining it. An alias can only be resolved by the server.
    LinkTarget,
    /// Invitation requests of the joined request rooms (one's own and, for an
    /// admin, those of the members), and the admin contacts that the user's
    /// server publishes.
    InviteRequests,
}

#[derive(Clone, Debug)]
pub enum Mutation {
    DeleteAccount,
    Join,
    /// "All in one" join: matrix.to link, `matrix:` URI, alias or ID; room or
    /// space; enters directly or asks for access, following the rule of the
    /// room.
    JoinAny,
    /// Ask to join (`knock`) a room or a space.
    Knock,
    /// List the room (or the space) in the public directory of the server.
    DirectoryVisibility,
    /// Joins several rooms of a space, one by one, with their `via`.
    JoinSelection,
    Leave,
    CreateRoom,
    CreateSpace,
    DirectMessage,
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
    EditSound,
    EditMeme,
    DeleteBoardEntry,
    /// Joins a room of a space, keeping its routing servers.
    SpaceJoin,
    /// Joins a space itself (matrix.to link, alias or opaque ID).
    AddSpaceJoin,
    /// Removes a room from the space (m.space.child, m.space.parent, access).
    SpaceUnlink,
    /// Attaches an existing room to the space.
    SpaceLink,
    /// Creates a room in the space then attaches it.
    SpaceCreateRoom,
    /// Changes the role of a member in the space and its common rooms.
    SpaceRole,
    /// Invites a person into the space.
    SpaceInvite,
    /// Renames the space and changes its description.
    SpaceEdit,
    /// Creates the library of the space, or invites its missing members.
    SpaceLibraryCreate,
    SpaceLibraryInvite,
    /// Kicks, bans or restores a member of the library.
    SpaceLibraryModerate,
    /// Leaves rooms of the space then the space itself.
    SpaceLeave,
    ConservationPreview,
    ConservationSave,
    /// Renames the room and changes its topic in a single request.
    RoomEdit,
    /// Join rule of the room: public, restricted to a space, or invitation.
    RoomJoinRule,
    /// Visibility of the history (`shared`, `invited`, `joined`).
    RoomHistory,
    /// Thresholds and power levels of the room (`m.room.power_levels`).
    RoomPowerLevels,
    /// Turns end-to-end encryption on: irreversible.
    RoomEncryption,
    /// Publishes (non-empty alias) or removes the address of the room:
    /// `PUT`/`DELETE /directory/room/{alias}` then `m.room.canonical_alias`.
    RoomAlias,
    /// Invitation request of a member to the admins of their server.
    InviteRequest,
    /// Answer of an admin to a request: the created link, or a refusal.
    InviteReply,
}

pub enum Action {
    ChatVideo { id: u64, owner: String, step: crate::chat_video::Step },
    /// Search for a newer version (updater.rs). `manual`: asked from Settings,
    /// which also shows "up to date" and the errors.
    UpdateCheck { beta: bool, manual: bool },
    /// Signed download, replacement in place then restart.
    UpdateInstall(crate::updater::UpdateInfo),
    CancelChatVideo(u64),
    /// Import of a sound or a meme from a URL: same steps as the chat
    /// (detection, installation, analysis), then a bounded download and a
    /// staged copy for the board.
    BoardUrl {
        id: u64,
        owner: String,
        step: crate::imports::BoardUrlStep,
    },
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
    /// Local compression of an attachment that is too large, under the limit.
    CompressAttachment {
        room: String,
        file: crate::composer::DraftFile,
        compression: crate::composer::Compression,
    },
    /// Stops the running compression of an attachment (identifier).
    CancelAttachmentCompression(String),
    SendDraft(crate::composer_backend::DraftBatch),
    CancelMessage(u64),
    ReadMessage {
        request: u64,
        room: String,
        event: String,
    },
    CancelAdmin(u64),
    CancelMedia(u64),
    LinkPreview {
        url: String,
        plan: crate::links::PreviewPlan,
    },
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
    /// Probes the devices while a sign-in QR code is shown: signals the first
    /// device missing from `baseline` (the phone that has just signed in).
    ProbePhone {
        baseline: Vec<String>,
    },
    VerificationQr {
        id: u64,
        payload: String,
    },
    Restore,
    /// Probes a server for the sign-in screen (without an account).
    ProbeServer(String),
    /// Is this identifier free? (while typing, without an account)
    CheckUsername {
        server: String,
        name: String,
    },
    /// Validity of a registration token, before the account is created.
    CheckRegistrationToken {
        server: String,
        token: String,
    },
    /// Is the connected account waiting for the approval of an admin?
    CheckSuspended,
    Login {
        server: String,
        username: String,
        password: String,
    },
    /// Creates an account with what the person filled in Sion.
    Register {
        server: String,
        request: sion_matrix::DemandeInscription,
    },
    /// Sign-in or sign-up on the page of the server, or of a provider.
    EnterByBrowser {
        server: String,
        entry: sion_matrix::EntreeNavigateur,
    },
    /// Sign-in authorised by a phone that scans the QR code of this computer.
    /// The servers only serve as a meeting point, tried in order.
    EnterByQr {
        servers: Vec<String>,
    },
    /// Account created in the browser: does it already have its recovery key?
    CheckNewAccount,
    /// Password rules of the server of the session.
    PasswordPolicy,
    /// Opens the page of the server where to manage this account.
    AccountPage {
        id: u64,
        action: sion_matrix::ActionCompte,
    },
    Logout,
    Select(String),
    MemberDetails(String),
    More(String),
    Pins(String),
    Transcripts {
        request: u64,
        room: String,
    },
    /// Publishes an already computed summary in its session room. No
    /// `m.room.message` is ever sent: dedicated type only.
    PublishTranscriptSummary {
        request: u64,
        room: String,
        session: String,
        payload: Value,
    },
    /// Facts for a deletion: the user's power, the content events (redacted
    /// ones included) and the members still joined. No state is changed.
    TranscriptDeleteFacts {
        request: u64,
        room: String,
    },
    /// Redaction of a single event, with a classified outcome
    /// (404/403/429/5xx).
    TranscriptRedact {
        request: u64,
        room: String,
        event: String,
    },
    /// `com.sion.transcript.deleted` tombstone (state) in the session room.
    TranscriptDeleteMark {
        request: u64,
        room: String,
        by: String,
        deleted_at: i64,
    },
    TranscriptKick {
        request: u64,
        room: String,
        user: String,
    },
    TranscriptLeaveForget {
        request: u64,
        room: String,
    },
    Send {
        room: String,
        text: String,
        reply: Option<String>,
        edit: Option<String>,
        /// Root of the thread where the message goes when it targets no reply
        /// (composer of an open thread, new thread in the "Separate threads"
        /// mode).
        thread: Option<String>,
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
    /// Avatar of the account cropped by the picture editor (256 px JPEG).
    ProfileAvatarUpload {
        jpeg: Vec<u8>,
    },
    /// Choose a picture and send it as the logo of the space.
    SpaceAvatar {
        id: u64,
        space: String,
    },
    /// Logo of a space cropped by the picture editor.
    SpaceAvatarUpload {
        id: u64,
        space: String,
        jpeg: Vec<u8>,
    },
    /// Choose a picture and send it as the logo of the room.
    RoomAvatar {
        id: u64,
        room: String,
    },
    /// Logo of a room cropped by the picture editor.
    RoomAvatarUpload {
        id: u64,
        room: String,
        jpeg: Vec<u8>,
    },
    /// `true` removes the banner; `false` opens the picker, then the 3:1 crop
    /// editor.
    ProfileBanner(bool),
    /// Banner cropped by the picture editor (3:1 JPEG).
    ProfileBannerUpload {
        jpeg: Vec<u8>,
    },
    /// Matched import: the UI ignores any result that does not carry the
    /// current request (closing, change of account or more recent choice).
    PickCameraBackground {
        request: u64,
    },
    Shortcuts(Box<Preferences>),
    /// Copies the picture itself into the system clipboard, then reports
    /// through `Event::ImageCopied` (matched to `request`).
    CopyImage {
        request: u64,
        url: String,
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
    /// How to enter this server; unreachable when the probe did not succeed in
    /// time.
    ServerProbe {
        server: String,
        entries: Box<sion_matrix::Entrees>,
    },
    UsernameChecked {
        server: String,
        name: String,
        result: sion_matrix::Disponibilite,
    },
    /// Page to open or e-mail to confirm during an entry.
    EntryProgress(sion_matrix::SuiviEntree),
    /// The account created in the browser is waiting for its recovery key.
    NewAccount(bool),
    PasswordPolicy(sion_matrix::PolitiqueMotDePasse),
    RegistrationToken {
        server: String,
        token: String,
        valid: Result<bool, String>,
    },
    /// Suspension verdict of the connected account (waiting for approval).
    Suspended(Result<bool, String>),
    UpdateChecked {
        manual: bool,
        result: Result<Option<crate::updater::UpdateInfo>, String>,
    },
    UpdateProgress {
        downloaded: u64,
        total: Option<u64>,
    },
    /// `Ok`: new version in place and started, the interface must quit.
    UpdateInstalled(Result<(), String>),
    /// Sion started again on this profile (deep_links.rs): come back to the
    /// front, and open the invitation link if there is one.
    Activate { link: Option<String> },
    /// Tauri profile import finished: the interface applies the imported
    /// settings and shows the report.
    TauriImported {
        preferences: Box<Preferences>,
        report: crate::tauri_import::ImportReport,
    },
    ChatVideo { id: u64, result: Result<crate::chat_video::Imported, String> },
    ChatVideoProgress { id: u64, phase: &'static str, percent: u64 },
    BoardUrl { id: u64, result: Result<crate::imports::BoardUrlOutcome, String> },
    BoardUrlProgress { id: u64, phase: &'static str, percent: u64 },
    AttachmentsSelected {
        request: u64,
        room: String,
        paths: Vec<PathBuf>,
    },
    AttachmentPrepared {
        room: String,
        id: String,
        result: Result<crate::composer_backend::PreparedFile, String>,
        /// Refused for its size: enough to offer a compression.
        oversize: Option<crate::composer::Oversize>,
    },
    /// Progress of the compression of an attachment (0 to 100).
    AttachmentProgress {
        id: String,
        percent: u8,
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
    AccountBanner {
        banner: Option<String>,
        error: Option<String>,
    },
    /// Banner picker closed without a picture for the editor: cancelled, or
    /// file refused (`error`).
    BannerPickClosed {
        error: Option<String>,
    },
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
    /// Avatar of the account: `selected` tells a refusal of the picker from a
    /// failed preparation or upload.
    AvatarChanged {
        selected: bool,
        result: Result<(), String>,
    },
    /// Picture chosen for an avatar: it goes to the crop editor.
    AvatarPicked {
        target: crate::image_crop::Target,
        bytes: Vec<u8>,
    },
    /// Icon chosen in the creation form of a room: uploaded as it is after the
    /// creation (no editor for the rooms).
    AdminRoomAvatar {
        name: String,
        bytes: Vec<u8>,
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
    /// Screen locked or off (`true`), then active again, from `screen_state`.
    ScreenAway(bool),
    Qr {
        id: u64,
        user: String,
        image: Arc<gpui::RenderImage>,
        expires_at: Option<i64>,
        /// Devices there before the sign-in token was issued.
        baseline: Vec<String>,
    },
    /// A device unknown to the probe has just appeared: the phone scanned the
    /// QR code.
    PhoneConnected {
        name: String,
    },
    /// Click or reply on a system notification (Linux only: elsewhere
    /// `notifications::Service::show` refuses to show any).
    #[cfg(target_os = "linux")]
    Notification {
        target: crate::notifications::Target,
        reply: Option<String>,
    },
    /// `Action::Restore` has answered: `false` when no session was resumed (new
    /// profile). `Connection` is not enough to say so, since the `Deconnecte`
    /// of a new profile is identical to the first `Deconnecte` of the watch:
    /// the interface learns here that it can show the sign-in form.
    RestoreFinished {
        resumed: bool,
    },
    Connection(EtatConnexion),
    Rooms(Vec<Salon>),
    HistoryLoaded {
        room: String,
        error: Option<String>,
    },
    Timeline(FilSalon),
    /// A membership or the levels of a room changed in the synchronisation: its
    /// cached member list must be read again. `None`: signals lost, read
    /// everything again.
    MembersChanged(Option<String>),
    Typing(Frappe),
    Receipts(LecturesSalon),
    Pins {
        room: String,
        pins: Vec<sion_matrix::ResumeEpingle>,
    },
    Sion(sion_matrix::EvenementSion),
    TranscriptHistory {
        request: u64,
        room: String,
        result: Result<Vec<sion_matrix::EvenementSion>, String>,
    },
    TranscriptSummaryPublished {
        request: u64,
        room: String,
        session: String,
        result: Result<(), String>,
    },
    TranscriptDeleteFacts {
        request: u64,
        room: String,
        result: Result<crate::transcript_delete::FaitsSuppression, String>,
    },
    TranscriptRedacted {
        request: u64,
        room: String,
        event: String,
        issue: sion_matrix::IssueRedaction,
    },
    /// Tombstone, kick or leave/forget: `step` is `tombstone`, `kick` or
    /// `leave`; a failed kick does not stop the queue.
    TranscriptDeleteStep {
        request: u64,
        room: String,
        step: String,
        result: Result<(), String>,
    },
    Trust(EtatVerification),
    Details {
        room: String,
        details: Result<DetailsSalon, String>,
    },
    Boards {
        board: Option<String>,
        /// Room really read (that of the historical soundboard when `board` is
        /// `None`): the interface looks there for changes.
        room: Option<String>,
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
    Preferences(Box<Preferences>),
    TtsEngine(String),
    /// Chosen camera background: private path and original name (shown under
    /// the thumbnail). `Cancelled` covers the closed picker; a failure carries
    /// a translation key.
    CameraBackground {
        request: u64,
        result: Result<crate::camera_import::Imported, crate::camera_import::Failure>,
    },
    Shortcut {
        generation: u64,
        action: String,
        pressed: bool,
    },
    ShortcutsActive(u64, bool),
    /// Sound, meme or toggle shortcuts that the system refused (key taken
    /// elsewhere); the others stay active. Empty: none.
    ShortcutsRefused(u64, Vec<String>),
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
    /// Result of `Action::CopyImage`: the UI only confirms its own request (a
    /// late answer must not relabel another click).
    ImageCopied {
        request: u64,
        result: Result<(), String>,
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
    Voice(crate::voice::VoiceEvent),
}

impl Event {
    /// Answer to a request of the interface: its number, then its data or its error.
    pub fn reply(&self) -> Option<(u64, Option<&Value>, Option<&str>)> {
        match self {
            Event::Completed { id, data } => Some((*id, Some(data), None)),
            Event::Failed {
                id: Some(id),
                message,
            } => Some((*id, None, Some(message))),
            _ => None,
        }
    }
}

/// `server\nsearch` of the Discover page: two optional fields. The server
/// accepts a pasted URL (`https://matrix.org/`).
pub(crate) fn discover_term(term: &str) -> (Option<&str>, Option<&str>) {
    let (serveur, recherche) = term.split_once('\n').unwrap_or((term, ""));
    let serveur = serveur.trim();
    let serveur = serveur
        .strip_prefix("https://")
        .or_else(|| serveur.strip_prefix("http://"))
        .unwrap_or(serveur)
        .trim_end_matches('/');
    let recherche = recherche.trim();
    (
        (!serveur.is_empty()).then_some(serveur),
        (!recherche.is_empty()).then_some(recherche),
    )
}

/// `(state_key, content)` memberships of a room, for [`knock_requests`].
fn adhesions_json(adhesions: &[sion_matrix::EtatSalon]) -> Vec<(String, Value)> {
    adhesions
        .iter()
        .map(|etat| (etat.state_key.clone(), etat.content.clone()))
        .collect()
}

/// Requests to join (`knock`) among the memberships, with the message left.
pub(crate) fn knock_requests(adhesions: &[(String, Value)]) -> Vec<Value> {
    adhesions
        .iter()
        .filter(|(_, contenu)| contenu["membership"] == "knock")
        .map(|(user, contenu)| {
            json!({
                "userId": user,
                "displayName": sion_matrix::nom_demande(user, contenu["displayname"].as_str()),
                "reason": contenu["reason"].as_str().unwrap_or_default().trim(),
            })
        })
        .collect()
}

pub(crate) fn space_common_rule(regle: Option<&Value>, espace: &str) -> bool {
    let Some(regle) = regle else {
        return false;
    };
    let join_rule = regle.get("join_rule").and_then(Value::as_str);
    if join_rule == Some("public") {
        return true;
    }
    matches!(join_rule, Some("restricted" | "knock_restricted"))
        && regle
            .get("allow")
            .and_then(Value::as_array)
            .is_some_and(|allow| {
                allow.iter().any(|entree| {
                    entree.get("type").and_then(Value::as_str) == Some("m.room_membership")
                        && entree.get("room_id").and_then(Value::as_str) == Some(espace)
                })
            })
}

/// Voice harness: only replaces the Matrix download of the reference excerpt
/// with a local WAV, still decoded by the real `Player`. The format is `<mxc> =
/// <path>` (first `=`), and the path must exist. No other media is redirected;
/// outside a debug build, the function does not exist.
#[cfg(debug_assertions)]
fn preview_voice_reference(url: &str) -> Option<PathBuf> {
    let specification = std::env::var("SION_GPUI_TEST_VOICE_REFERENCE").ok()?;
    let (mxc, path) = specification.split_once('=')?;
    if mxc != url {
        return None;
    }
    let path = PathBuf::from(path);
    path.is_file().then_some(path)
}

/// Development preview mode: the fixture server of the links listens on the
/// loopback. Never true outside a debug build.
fn link_fixture_allows_private() -> bool {
    cfg!(debug_assertions) && std::env::var_os("SION_GPUI_PREVIEW_LINK_FIXTURE").is_some()
}

/// http(s) media: picture of a link preview, GIF, cue sound. The address often
/// comes from someone else's message and leaves from this machine: never to a
/// local or private target, neither at first, nor after a redirection, nor
/// through a name that points there (same guard as the previews, shared
/// module).
pub(crate) async fn download_http(url: &str, allow_private: bool) -> Result<Vec<u8>> {
    const MAX_BYTES: usize = 100 * 1024 * 1024;
    static PUBLIC: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    crate::link_preview_fetch::validate_preview_url_with(url, allow_private)
        .map_err(anyhow::Error::msg)?;
    let client = if allow_private {
        reqwest::Client::new()
    } else {
        PUBLIC
            .get_or_init(|| {
                crate::link_preview_fetch::public_client_builder()
                    .build()
                    .unwrap_or_else(|error| {
                        log::error!("[Sion] client HTTP des médias indisponible : {error}");
                        crate::link_preview_fetch::client().clone()
                    })
            })
            .clone()
    };
    let mut response = client.get(url).send().await?.error_for_status()?;
    anyhow::ensure!(
        response.content_length().unwrap_or(0) <= MAX_BYTES as u64,
        t("gpui.ui.media_too_large")
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            bytes.len() + chunk.len() <= MAX_BYTES,
            t("gpui.ui.media_too_large")
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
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
    /// Import files created by this instance, deleted at closing without
    /// depending on an action dispatch.
    pub(crate) import_temps: std::sync::Arc<crate::imports::ImportTemps>,
    authentication: Arc<tokio::sync::Mutex<()>>,
    room_requests: crate::room_requests::RoomRequests,
    pub(crate) image_fetches: Arc<tokio::sync::Semaphore>,
    /// Session memory of the link previews (refused server).
    pub(crate) server_previews: Arc<crate::links::ServerPreviewStatus>,
    preferences: std::sync::Mutex<(u64, Preferences)>,
    preference_write: tokio::sync::Mutex<()>,
    pub notifications: crate::notifications::Service,
    pub voice: Arc<crate::voice::VoiceService>,
}

impl Backend {
    pub(crate) fn preferences_snapshot(&self) -> Preferences {
        self.preferences.lock_or_recover().1.clone()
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
            device_name(),
            vault,
        ));
        let backend = Arc::new(Self {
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
            import_temps: std::sync::Arc::new(crate::imports::ImportTemps::new()),
            directory,
            events,
            authentication: Arc::new(tokio::sync::Mutex::new(())),
            room_requests: Default::default(),
            image_fetches: Arc::new(tokio::sync::Semaphore::new(4)),
            server_previews: Arc::new(Default::default()),
            preferences: std::sync::Mutex::new((0, preferences.clone())),
            preference_write: tokio::sync::Mutex::new(()),
            notifications: Default::default(),
        });
        backend.watch();
        Ok((backend, receiver))
    }

    /// Global shortcuts of the startup. Called once the logs are installed: on
    /// Windows, the registration (`RegisterHotKey`) is immediate and its lines
    /// would be lost.
    pub fn start_shortcuts(self: &Arc<Self>, preferences: &Preferences) {
        if preferences.global_shortcuts {
            crate::shortcuts::configure(
                &self.runtime,
                self.events.clone(),
                true,
                crate::shortcuts::bindings(preferences),
            );
        }
    }

    fn watch(self: &Arc<Self>) {
        let mut entry = self.core.suivi_entree();
        let tx = self.events.clone();
        self.runtime.spawn(async move {
            while entry.changed().await.is_ok() {
                let progress = entry.borrow_and_update().clone();
                if tx.send(Event::EntryProgress(progress)).await.is_err() {
                    break;
                }
            }
        });
        let mut connection = self.core.etat();
        let tx = self.events.clone();
        let core = self.core.clone();
        let server_previews = self.server_previews.clone();
        self.runtime.spawn(async move {
            let mut navigation: Option<tokio::task::JoinHandle<()>> = None;
            let mut session = None;
            loop {
                let state = connection.borrow_and_update().clone();
                let next = match &state {
                    EtatConnexion::Connecte {
                        utilisateur,
                        appareil,
                        ..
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
                        // Reconnection: the server may have been updated, the
                        // server previews can be asked again.
                        server_previews.reset();
                        // Name of the device with the current version: a
                        // session taken over from the 2.0 client (or named
                        // "Sion GPUI" by the first versions) follows the
                        // updates; a name chosen by the user stays.
                        let label = core.clone();
                        tokio::spawn(async move {
                            match label.rafraichir_nom_appareil(&device_name()).await {
                                Ok(true) => log::info!("[Sion][session] nom de l'appareil : {}", device_name()),
                                Ok(false) => {}
                                Err(error) => log::warn!("[Sion][session] nom de l'appareil inchangé : {error}"),
                            }
                        });
                        // Migration of the rights: `com.sion.call.left`
                        // (departure witness), like the client version, is
                        // opened to the members. Idempotent, and only where the
                        // levels can be changed.
                        let migration = core.clone();
                        tokio::spawn(async move {
                            if let Ok(n) = migration.ouvrir_droit_version().await
                                && n > 0 {
                                    log::info!("[Sion][vocal] droits d'annonce ouverts dans {n} salon(s)");
                                }
                            // Then the version of this client in each room
                            // (`com.sion.client_version`): otherwise the
                            // members would see the last version announced by
                            // an older client. Only the rooms where it has
                            // changed are written.
                            let ts = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map_or(0, |d| d.as_millis() as i64);
                            match migration
                                .publier_version(env!("CARGO_PKG_VERSION"), operating_system(), ts)
                                .await
                            {
                                Ok(0) => {}
                                Ok(n) => log::info!(
                                    "[Sion][session] version {} annoncée dans {n} salon(s)",
                                    env!("CARGO_PKG_VERSION")
                                ),
                                Err(error) => log::warn!("[Sion][session] version non annoncée : {error}"),
                            }
                        });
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
        let mut membres = self.core.membres_modifies();
        let tx = self.events.clone();
        self.runtime.spawn(async move {
            loop {
                let event = match membres.recv().await {
                    Ok(room) => Event::MembersChanged(Some(room)),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        Event::MembersChanged(None)
                    }
                    Err(_) => break,
                };
                if tx.send(event).await.is_err() {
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
        let voice = Arc::downgrade(&self.voice);
        self.runtime.spawn(async move {
            loop {
                match events.recv().await {
                    Ok(event) => {
                        if event.type_ == "com.sion.transcript.session"
                            && let Some(voice) = voice.upgrade() {
                                voice.dispatch(crate::voice::VoiceCommand::TranscriptSession(
                                    event.clone(),
                                ));
                            }
                        if event.type_ == crate::transcription::V2_MARKER_EVENT_TYPE
                            && let Some(voice) = voice.upgrade() {
                                voice.dispatch(crate::voice::VoiceCommand::TranscriptMarkerV2(
                                    event.clone(),
                                ));
                            }
                        // Join request of a latecomer: the voice service checks
                        // the link and invites the sender if they are in the
                        // call.
                        if event.type_ == crate::transcription::JOIN_REQUEST_EVENT_TYPE
                            && let Some(voice) = voice.upgrade() {
                                voice.dispatch(crate::voice::VoiceCommand::TranscriptJoinOffer(
                                    event.clone(),
                                ));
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

    /// Gives up the waiting entry; its action returns "M_SION_ANNULEE". Outside
    /// the action queue, which it occupies.
    pub fn cancel_entry(&self) {
        self.core.annuler_entree();
    }

    /// Code read on the phone. Outside the action queue, which the sign-in
    /// occupies; a wrong code makes it fail.
    pub fn send_qr_code(&self, code: String) {
        let core = self.core.clone();
        self.runtime.spawn(async move { core.envoyer_code_qr(&code).await });
    }

    pub fn resend_mail(&self) {
        self.core.renvoyer_courriel();
    }

    /// Preview: made-up event, delivered like those of the engine.
    #[cfg(debug_assertions)]
    pub fn inject(&self, event: Event) {
        let _ = self.events.try_send(event);
    }

    pub fn dispatch(self: &Arc<Self>, action: Action) {
        // Sign-in screen: probes independent of the action queue, a slow one
        // does not hold back the sign-in.
        if let Action::ProbeServer(server) = action {
            let events = self.events.clone();
            self.runtime.spawn(async move {
                let entries = tokio::time::timeout(
                    std::time::Duration::from_secs(12),
                    sion_matrix::CoeurMatrix::sonder_entrees(&server),
                )
                .await
                .unwrap_or_default();
                let entries = Box::new(entries);
                let _ = events.send(Event::ServerProbe { server, entries }).await;
            });
            return;
        }
        if let Action::CheckUsername { server, name } = action {
            let events = self.events.clone();
            self.runtime.spawn(async move {
                let result = tokio::time::timeout(
                    std::time::Duration::from_secs(12),
                    sion_matrix::CoeurMatrix::verifier_nom(&server, &name),
                )
                .await
                .unwrap_or(sion_matrix::Disponibilite::Inconnue);
                let _ = events.send(Event::UsernameChecked { server, name, result }).await;
            });
            return;
        }
        if let Action::PasswordPolicy = action {
            let events = self.events.clone();
            let core = self.core.clone();
            self.runtime.spawn(async move {
                let policy = core.politique_mot_de_passe().await;
                let _ = events.send(Event::PasswordPolicy(policy)).await;
            });
            return;
        }
        if let Action::CheckNewAccount = action {
            let events = self.events.clone();
            let core = self.core.clone();
            self.runtime.spawn(async move {
                let needed = core.a_besoin_amorcage().await.unwrap_or_else(|error| {
                    log::warn!("[Sion][inscription] état du chiffrement illisible : {error}");
                    false
                });
                let _ = events.send(Event::NewAccount(needed)).await;
            });
            return;
        }
        if let Action::CheckRegistrationToken { server, token } = action {
            let events = self.events.clone();
            self.runtime.spawn(async move {
                let valid = match tokio::time::timeout(
                    std::time::Duration::from_secs(12),
                    sion_matrix::CoeurMatrix::jeton_inscription_valide(&server, &token),
                )
                .await
                {
                    Ok(result) => result.map_err(|e| e.to_string()),
                    Err(_) => Err("délai dépassé".into()),
                };
                let _ = events
                    .send(Event::RegistrationToken { server, token, valid })
                    .await;
            });
            return;
        }
        if let Action::CheckSuspended = action {
            let events = self.events.clone();
            let core = self.core.clone();
            self.runtime.spawn(async move {
                let result = core.est_suspendu().await.map_err(|e| e.to_string());
                let _ = events.send(Event::Suspended(result)).await;
            });
            return;
        }
        if let Action::UpdateCheck { beta, manual } = action {
            let events = self.events.clone();
            self.runtime.spawn(async move {
                let result = crate::updater::check(beta).await.map_err(|e| format!("{e:#}"));
                if let Err(error) = &result {
                    log::warn!("[Sion][mise-a-jour] recherche impossible : {error}");
                }
                let _ = events.send(Event::UpdateChecked { manual, result }).await;
            });
            return;
        }
        if let Action::UpdateInstall(info) = action {
            let events = self.events.clone();
            self.runtime.spawn(async move {
                let result = async {
                    let installation = crate::updater::installation()
                        .ok_or_else(|| anyhow::anyhow!(t("gpui.update.notPackaged")))?;
                    let progress = events.clone();
                    let package =
                        crate::updater::download(&info, &installation, move |downloaded, total| {
                            let _ = progress.try_send(Event::UpdateProgress { downloaded, total });
                        })
                        .await?;
                    log::info!("[Sion][mise-a-jour] {} téléchargée et vérifiée", info.version);
                    tokio::task::spawn_blocking(move || {
                        crate::updater::install(&installation, &package)
                    })
                    .await?
                }
                .await
                .map_err(|e: anyhow::Error| format!("{e:#}"));
                if let Err(error) = &result {
                    log::warn!("[Sion][mise-a-jour] installation échouée : {error}");
                }
                let _ = events.send(Event::UpdateInstalled(result)).await;
            });
            return;
        }
        if let Action::CancelAttachmentCompression(id) = &action {
            sion_inference::cancel_media(crate::composer_backend::compression_job(id));
            return;
        }
        if let Action::CompressAttachment {
            room,
            file,
            compression,
        } = action
        {
            let backend = self.clone();
            self.runtime.spawn(async move {
                let id = file.id.clone();
                let progress = {
                    let (events, id) = (backend.events.clone(), id.clone());
                    move |percent: u8| {
                        let _ = events.try_send(Event::AttachmentProgress {
                            id: id.clone(),
                            percent,
                        });
                    }
                };
                let result = backend
                    .compress_draft_file(file, compression, progress)
                    .await
                    .map_err(|e| e.to_string());
                let _ = backend
                    .events
                    .send(Event::AttachmentPrepared {
                        room,
                        id,
                        result,
                        oversize: None,
                    })
                    .await;
            });
            return;
        }
        if let Action::CancelChatVideo(id) = &action {
            self.chat_video_cancellations.lock_or_recover().remove(id);
            sion_inference::cancel_media(format!("gpui-chat-video-{id}"));
            return;
        }
        if matches!(&action, Action::Logout) { self.cancel_chat_videos(); }
        if let Action::ChatVideo { id, owner, step } = action {
            let (cancel, mut receive) = tokio::sync::oneshot::channel();
            self.chat_video_cancellations.lock_or_recover().insert(id, cancel);
            let backend = self.clone();
            self.runtime.spawn(async move {
                tokio::select! {
                    biased;
                    _ = &mut receive => {},
                    result = backend.chat_video(id, owner, step) => {
                        if let Err(error) = result { let _ = backend.events.send(Event::ChatVideo { id, result: Err(error.to_string()) }).await; }
                    }
                }
                backend.chat_video_cancellations.lock_or_recover().remove(&id);
            });
            return;
        }
        if let Action::BoardUrl { id, owner, step } = action {
            let backend = self.clone();
            self.runtime.spawn(async move {
                if let Err(error) = backend.board_url(id, owner, step).await {
                    let _ = backend
                        .events
                        .send(Event::BoardUrl {
                            id,
                            result: Err(error.to_string()),
                        })
                        .await;
                }
            });
            return;
        }
        if let Action::Pins(room) = &action {
            let room = room.clone();
            let mut pending = self.pin_refreshes.lock_or_recover();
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
                        let mut pending = backend.pin_refreshes.lock_or_recover();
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
            if let Some(cancel) = self.message_cancellations.lock_or_recover().remove(id) {
                let _ = cancel.send(());
            }
            return;
        }
        if let Action::CancelAdmin(id) = &action {
            if let Some(cancel) = self.admin_cancellations.lock_or_recover().remove(id) {
                let _ = cancel.send(());
            }
            return;
        }
        if let Action::CancelMedia(id) = &action {
            if let Some(cancel) = self.media_cancellations.lock_or_recover().remove(id) {
                let _ = cancel.send(());
            }
            return;
        }
        if matches!(&action, Action::Logout) {
            self.draft_cancellations.lock_or_recover().clear();
            self.message_cancellations.lock_or_recover().clear();
            self.admin_cancellations.lock_or_recover().clear();
            self.media_cancellations.lock_or_recover().clear();
        }
        let admin_request = match &action {
            Action::Query {
                id,
                kind:
                    Query::AdminAccounts
                        | Query::AdminAdmission
                        | Query::AdminStats
                        | Query::AdminHealth
                        | Query::AdminRooms,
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
                .lock_or_recover()
                .insert(id, cancel);
            Some(receive)
        } else if let Some(id) = message_request {
            let (cancel, receive) = tokio::sync::oneshot::channel();
            self.message_cancellations
                .lock_or_recover()
                .insert(id, cancel);
            Some(receive)
        } else if let Some(id) = admin_request {
            let (cancel, receive) = tokio::sync::oneshot::channel();
            self.admin_cancellations
                .lock_or_recover()
                .insert(id, cancel);
            Some(receive)
        } else if let Action::OpenMedia { request, .. } = &action {
            let (cancel, receive) = tokio::sync::oneshot::channel();
            self.media_cancellations
                .lock_or_recover()
                .insert(*request, cancel);
            Some(receive)
        } else {
            None
        };
        // The history takes its place in `execute`: it gives it back before
        // announcing `HistoryLoaded`, which the interface may answer with the
        // next page without finding it still busy.
        let request = match &action {
            Action::Select(room) => {
                let Some(permit) = self.room_requests.start("details", room) else {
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
                | Action::AccountPage { id, .. }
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
                    .lock_or_recover()
                    .remove(&request);
            }
            if let Some(id) = admin_request {
                backend.admin_cancellations.lock_or_recover().remove(&id);
            }
            if let Some(id) = message_request {
                backend.message_cancellations.lock_or_recover().remove(&id);
            }
            if let Some(id) = draft_request {
                backend.draft_cancellations.lock_or_recover().remove(&id);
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
                let described = file.clone();
                let (result, oversize) = match self.prepare_draft_file(file, clipboard).await {
                    Ok(prepared) => (Ok(prepared), None),
                    Err(error) => (
                        Err(error.to_string()),
                        crate::composer_backend::oversize(&error, &described),
                    ),
                };
                self.events
                    .send(Event::AttachmentPrepared {
                        room,
                        id,
                        result,
                        oversize,
                    })
                    .await?;
            }
            Action::CompressAttachment { .. } | Action::CancelAttachmentCompression(_) => {
                unreachable!()
            }
            Action::DiscardAttachment(file) => self.discard_draft_file(&file).await,
            Action::ChatVideo { .. } | Action::CancelChatVideo(_) => unreachable!(),
            Action::BoardUrl { .. } => unreachable!(),
            Action::UpdateCheck { .. } | Action::UpdateInstall(_) => unreachable!(),
            // Handled apart by `dispatch`, outside the action queue.
            Action::ProbeServer(_)
            | Action::CheckUsername { .. }
            | Action::CheckRegistrationToken { .. }
            | Action::CheckNewAccount
            | Action::PasswordPolicy
            | Action::CheckSuspended => unreachable!(),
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
                if !self.message_cancellations.lock_or_recover()
                    .contains_key(&request)
                {
                    return Ok(());
                }
                let result = self
                    .core
                    .message(&room, &event)
                    .await
                    .map_err(|e| e.to_string());
                if !self.message_cancellations.lock_or_recover()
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
            Action::LinkPreview { url, plan } => {
                use crate::links::PreviewPlan;
                enum ServerAnswer {
                    Preview(crate::links::Preview),
                    Nothing,
                    Refused {
                        status: Option<u16>,
                        message: String,
                    },
                }
                static FETCHES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
                let _permit = FETCHES.acquire().await?;
                let server_first = matches!(plan, PreviewPlan::ServerThenClient | PreviewPlan::Server);
                let client_fallback =
                    matches!(plan, PreviewPlan::ServerThenClient | PreviewPlan::Client);
                if plan == PreviewPlan::None {
                    self.events
                        .send(Event::LinkPreview { url, preview: None })
                        .await?;
                    return Ok(());
                }
                // 1) Server: standard Matrix endpoint, 10 s limit.
                let answer = if server_first && !self.server_previews.unavailable() {
                    match tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        let Some(client) = self.core.client().await else {
                            return ServerAnswer::Nothing;
                        };
                        match client.media().get_media_preview(&url, None).await {
                            Ok(Some(raw)) if raw.get().len() <= 512 * 1024 => {
                                serde_json::from_str::<Value>(raw.get())
                                    .ok()
                                    .and_then(|value| crate::links::parse(&value))
                                    .map(ServerAnswer::Preview)
                                    .unwrap_or(ServerAnswer::Nothing)
                            }
                            Ok(_) => ServerAnswer::Nothing,
                            Err(error) => {
                                let status = match &error {
                                    sion_matrix::MatrixError::Http(http) => http
                                        .as_client_api_error()
                                        .map(|api| api.status_code.as_u16()),
                                    _ => None,
                                };
                                ServerAnswer::Refused {
                                    status,
                                    message: error.to_string(),
                                }
                            }
                        }
                    })
                    .await
                    {
                        Ok(answer) => answer,
                        Err(_) => ServerAnswer::Refused {
                            status: None,
                            message: "timeout".into(),
                        },
                    }
                } else {
                    ServerAnswer::Nothing
                };
                let mut preview = match answer {
                    ServerAnswer::Preview(preview) => {
                        self.server_previews.note_available();
                        Some(preview)
                    }
                    ServerAnswer::Nothing => None,
                    ServerAnswer::Refused { status, message } => {
                        // An explicit refusal (endpoint turned off) holds for
                        // the whole session; an empty answer does not: it only
                        // concerns this URL.
                        if crate::links::server_failure_disables(status, &message) {
                            self.server_previews.disable();
                        }
                        log::debug!(
                            "[Sion][liens] aperçu serveur indisponible pour {url}: {message}"
                        );
                        None
                    }
                };
                // 2) Device, as a fallback (or alone, following the setting).
                //    The SSRF guard is in the shared module.
                if preview.is_none() && client_fallback {
                    let allow_private = link_fixture_allows_private();
                    preview = tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        crate::link_preview_fetch::fetch_link_preview_allowing_private(
                            &url,
                            allow_private,
                        ),
                    )
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .map(Into::into);
                }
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
                // The set of the devices is read BEFORE the token is issued, so
                // that the probe does not take a device already there for the
                // phone that scans.
                let baseline: Vec<String> = self
                    .core
                    .appareils()
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|appareil| appareil.device_id)
                    .collect();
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
                        baseline,
                    })
                    .await?;
            }
            Action::ProbePhone { baseline } => {
                if let Ok(appareils) = self.core.appareils().await
                    && let Some(appareil) = appareils
                        .into_iter()
                        .find(|appareil| !baseline.contains(&appareil.device_id))
                    {
                        let name = appareil
                            .display_name
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or(appareil.device_id);
                        self.events.send(Event::PhoneConnected { name }).await?;
                    }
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
                        baseline: Vec::new(),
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
                self.native_inference(id, &command, fields).await?;
            }
            Action::Restore => {
                let _guard = self.authentication.lock().await;
                let resumed = self.core.reprendre().await?;
                // Resuming without a session does not change the observable
                // state (it stays "Deconnecte"): without this event the form
                // would stay disabled on a new profile. An error leaves through
                // the generic `Event::Failed`.
                self.events.send(Event::RestoreFinished { resumed }).await?;
                // A reconnection may mean an updated server: the server
                // previews can be asked again.
                self.server_previews.reset();
            }
            Action::Login {
                server,
                username,
                password,
            } => {
                let _guard = self.authentication.lock().await;
                self.core.connecter(&server, &username, &password).await?;
                self.server_previews.reset();
            }
            Action::Register { server, request } => {
                let _guard = self.authentication.lock().await;
                self.core.inscrire(&server, request).await?;
                self.server_previews.reset();
            }
            Action::EnterByBrowser { server, entry } => {
                let _guard = self.authentication.lock().await;
                let back = sion_matrix::Retour::Local {
                    titre: t("entry.returnTitle").to_owned(),
                    texte: t("entry.returnText").to_owned(),
                };
                self.core.entrer_par_navigateur(&server, entry, back).await?;
                self.server_previews.reset();
            }
            Action::EnterByQr { servers } => {
                let _guard = self.authentication.lock().await;
                self.core.entrer_par_qr(&servers).await?;
                self.server_previews.reset();
            }
            Action::AccountPage { action, .. } => {
                let page = self.core.page_compte(action).await?;
                let page = page.ok_or_else(|| anyhow::anyhow!(t("auth.errorForbidden")))?;
                open::that_detached(page)?;
                self.events.send(Event::Notice(t("entry.accountPageOpened").to_owned())).await?;
            }
            Action::Logout => {
                let _guard = self.authentication.lock().await;
                self.voice.leave().await;
                self.core.deconnecter().await?;
                self.server_previews.reset();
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
                let Some(permit) = self.room_requests.start("history", &room) else {
                    return Ok(());
                };
                let error = self
                    .core
                    .charger_historique(&room)
                    .await
                    .err()
                    .map(|e| e.to_string());
                drop(permit);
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
            Action::Transcripts { request, room } => {
                // The result (success or failure) goes back on the dedicated
                // matched event: a `?` would leave the interface loading, with
                // the generic error text instead of the panel.
                let result = self
                    .core
                    .historique_filtre(
                        &room,
                        &[
                            "com.sion.transcript".into(),
                            "com.sion.transcript.session".into(),
                            "com.sion.transcript.summary".into(),
                            crate::transcription::V2_MARKER_EVENT_TYPE.into(),
                        ],
                    )
                    .await
                    .map_err(|error| error.to_string());
                let _ = self
                    .events
                    .send(Event::TranscriptHistory {
                        request,
                        room,
                        result,
                    })
                    .await;
            }
            Action::PublishTranscriptSummary {
                request,
                room,
                session,
                payload,
            } => {
                // Dedicated type only: never `m.room.message`, the summary must
                // not appear in the chat.
                let result = self
                    .core
                    .envoyer_evenement(&room, "com.sion.transcript.summary", payload)
                    .await
                    .map(|_| ())
                    .map_err(|error| error.to_string());
                let _ = self
                    .events
                    .send(Event::TranscriptSummaryPublished {
                        request,
                        room,
                        session,
                        result,
                    })
                    .await;
            }
            Action::TranscriptDeleteFacts { request, room } => {
                let result = async {
                    let power = self
                        .core
                        .mon_pouvoir(&room)
                        .await
                        .map_err(|error| error.to_string())?;
                    let events = self
                        .core
                        .evenements_suppression(&room)
                        .await
                        .map_err(|error| error.to_string())?;
                    let members = self
                        .core
                        .membres_a_expulser(&room)
                        .await
                        .map_err(|error| error.to_string())?;
                    Ok(crate::transcript_delete::FaitsSuppression {
                        power,
                        events: events
                            .into_iter()
                            .map(|event| crate::transcript_delete::EvenementContenu {
                                id: event.id,
                                type_: event.type_,
                                sender: event.sender,
                                supprime: event.supprime,
                            })
                            .collect(),
                        members,
                    })
                }
                .await;
                let _ = self
                    .events
                    .send(Event::TranscriptDeleteFacts {
                        request,
                        room,
                        result,
                    })
                    .await;
            }
            Action::TranscriptRedact {
                request,
                room,
                event,
            } => {
                let issue = self.core.rediger_un(&room, &event).await;
                let issue = match issue {
                    Ok(issue) => issue,
                    Err(error) => sion_matrix::IssueRedaction::Temporaire(error.to_string()),
                };
                let _ = self
                    .events
                    .send(Event::TranscriptRedacted {
                        request,
                        room,
                        event,
                        issue,
                    })
                    .await;
            }
            Action::TranscriptDeleteMark {
                request,
                room,
                by,
                deleted_at,
            } => {
                let result = self
                    .core
                    .marquer_session_supprimee(&room, sion_matrix::marqueur_suppression(&by, deleted_at))
                    .await
                    .map_err(|error| error.to_string());
                let _ = self
                    .events
                    .send(Event::TranscriptDeleteStep {
                        request,
                        room,
                        step: "tombstone".into(),
                        result,
                    })
                    .await;
            }
            Action::TranscriptKick {
                request,
                room,
                user,
            } => {
                let result = self
                    .core
                    .expulser_de(&room, &user, "Session supprimée")
                    .await
                    .map_err(|error| error.to_string());
                let _ = self
                    .events
                    .send(Event::TranscriptDeleteStep {
                        request,
                        room,
                        step: "kick".into(),
                        result,
                    })
                    .await;
            }
            Action::TranscriptLeaveForget { request, room } => {
                let result = self
                    .core
                    .oublier_salon(&room)
                    .await
                    .map_err(|error| error.to_string());
                let _ = self
                    .events
                    .send(Event::TranscriptDeleteStep {
                        request,
                        room,
                        step: "leave".into(),
                        result,
                    })
                    .await;
            }
            Action::Send {
                room,
                text,
                reply,
                edit,
                thread,
                transaction,
            } => {
                let result = if let Some(event) = edit {
                    self.core.editer(&room, &event, &text).await
                } else if let Some(event) = reply {
                    self.core
                        .repondre_transaction(&room, &event, &text, Some(&transaction))
                        .await
                } else if let Some(root) = thread {
                    self.core
                        .envoyer_dans_fil_transaction(&room, &root, &text, Some(&transaction))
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
                    // Local test: the measured duration is not announced here (no
                    // badge, no playback event sent to the room).
                    crate::media::play_clip(path, gain, self.events.clone())
                        .await
                        .map(|_measured_ms| ())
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
            Action::ProfileBanner(true) => {
                let result = self.core.changer_banniere(None).await;
                self.send_banner(result.map_err(anyhow::Error::from)).await?;
            }
            Action::ProfileBanner(false) => {
                // The chosen file goes to the cropping window (3:1 band), which
                // gives back the JPEG to upload. A cancelled choice frees the button.
                let event = match crate::image_crop::pick().await {
                    None => Event::BannerPickClosed { error: None },
                    Some((_, Ok(bytes))) => Event::AvatarPicked {
                        target: crate::image_crop::Target::Banner,
                        bytes,
                    },
                    Some((_, Err(error))) => Event::BannerPickClosed { error: Some(error) },
                };
                self.events.send(event).await?;
            }
            Action::ProfileBannerUpload { jpeg } => {
                let mime = crate::image_crop::mime(&jpeg);
                let result = self
                    .core
                    .changer_banniere(Some((jpeg, mime.into())))
                    .await;
                self.send_banner(result.map_err(anyhow::Error::from)).await?;
            }
            Action::ProfileAvatar => {
                // The cropping window produces the 256 px square.
                let event = match crate::image_crop::pick().await {
                    None => Event::AvatarChanged { selected: false, result: Ok(()) },
                    Some((_, Ok(bytes))) => Event::AvatarPicked {
                        target: crate::image_crop::Target::Account,
                        bytes,
                    },
                    Some((_, Err(message))) => Event::AvatarChanged {
                        selected: true,
                        result: Err(message),
                    },
                };
                self.events.send(event).await?;
            }
            Action::ProfileAvatarUpload { jpeg } => {
                let result = async {
                    let mime = crate::image_crop::mime(&jpeg);
                    self.core.changer_avatar(jpeg, mime).await?;
                    self.publish_profile().await?;
                    Ok::<(), anyhow::Error>(())
                }
                .await
                .map_err(|error| error.to_string());
                let success = result.is_ok();
                self.events
                    .send(Event::AvatarChanged {
                        selected: true,
                        result,
                    })
                    .await?;
                if success {
                    self.notice(t("gpui.ui.profile_picture_updated")).await;
                }
            }
            Action::SpaceAvatar { id, space } => {
                self.pick_room_avatar(crate::image_crop::Target::Space(space), Some(id))
                    .await?;
            }
            Action::SpaceAvatarUpload { id, space, jpeg } => {
                let mime = crate::image_crop::mime(&jpeg);
                self.core
                    .changer_avatar_salon(&space, jpeg, mime)
                    .await?;
                self.events
                    .send(Event::Completed {
                        id,
                        data: json!({ "space_avatar": space }),
                    })
                    .await?;
            }
            Action::RoomAvatar { id, room } => {
                self.pick_room_avatar(crate::image_crop::Target::Room(room), Some(id))
                    .await?;
            }
            Action::RoomAvatarUpload { id, room, jpeg } => {
                let mime = crate::image_crop::mime(&jpeg);
                self.core
                    .changer_avatar_salon(&room, jpeg, mime)
                    .await?;
                self.events
                    .send(Event::Completed {
                        id,
                        data: json!({ "room_avatar": room }),
                    })
                    .await?;
            }
            Action::PickCameraBackground { request } => {
                let Some(source) = pick_camera_background_source().await else {
                    self.events
                        .send(Event::CameraBackground {
                            request,
                            result: Err(crate::camera_import::Failure::Cancelled),
                        })
                        .await?;
                    return Ok(());
                };
                let directory = self.directory.clone();
                let result = tokio::task::spawn_blocking(move || {
                    crate::camera_import::import(
                        &directory,
                        &source,
                        &std::sync::atomic::AtomicBool::new(false),
                    )
                })
                .await?;
                self.events
                    .send(Event::CameraBackground { request, result })
                    .await?;
            }
            Action::CopyImage { request, url } => {
                // Same source as "Save" (`media_bytes`), but any error comes
                // back in `Event::ImageCopied` to stay matched.
                let copied: anyhow::Result<()> = async {
                    let bytes = self.media_bytes(&url).await?;
                    tokio::task::spawn_blocking(move || {
                        crate::clipboard_image::copy_image_bytes(bytes)
                    })
                    .await
                    .map_err(|e| anyhow::anyhow!(e.to_string()))?
                    .map_err(|e| anyhow::anyhow!(e))
                }
                .await;
                self.events
                    .send(Event::ImageCopied {
                        request,
                        result: copied.map_err(|e| e.to_string()),
                    })
                    .await?;
            }
            Action::OpenMedia { request, url, name } => {
                // Voice harness: the only replaced network border is the
                // download of the reference excerpt. The local file then goes
                // through the real `Player` and the real decoder, like a cached
                // media. Never active outside a debug build.
                #[cfg(debug_assertions)]
                let path = match preview_voice_reference(&url) {
                    Some(path) => path,
                    None => self.cached_media(&url, &name).await?,
                };
                #[cfg(not(debug_assertions))]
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

    /// Result of a change of banner (new address, or removal).
    async fn send_banner(&self, result: Result<Option<String>>) -> Result<()> {
        let event = match result {
            Ok(banner) => Event::AccountBanner {
                banner,
                error: None,
            },
            Err(error) => Event::AccountBanner {
                banner: None,
                error: Some(error.to_string()),
            },
        };
        self.events.send(event).await?;
        Ok(())
    }

    /// Picture picker of a space or a room: the file goes to the crop editor,
    /// which returns a 256 px square to upload.
    async fn pick_room_avatar(
        &self,
        target: crate::image_crop::Target,
        id: Option<u64>,
    ) -> Result<()> {
        let event = match (crate::image_crop::pick().await, id) {
            (None, _) => return Ok(()),
            (Some((_, Ok(bytes))), _) => Event::AvatarPicked { target, bytes },
            (Some((_, Err(message))), Some(id)) => Event::Completed {
                id,
                data: json!({ "avatar_error": message }),
            },
            (Some((_, Err(message))), None) => Event::Failed { id: None, message },
        };
        self.events.send(event).await?;
        Ok(())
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
            Query::Boards => {
                self.load_boards((!room.is_empty()).then(|| room.to_owned()))
                    .await?;
                Value::Null
            }
            Query::Directory => {
                serde_json::to_value(self.core.rechercher_utilisateurs(term).await?)?
            }
            Query::KnownPeople => json!({ "utilisateurs": self.core.contacts_connus().await? }),
            Query::Discover => {
                // `server\nsearch`: empty = the directory of the user's own
                // server.
                let (serveur, recherche) = discover_term(term);
                self.core.annuaire_public(serveur, recherche).await?
            }
            Query::SpaceHierarchy => {
                // The hierarchy is paginated (`next_batch`): stopping at the
                // first page would lose the rooms of the next ones.
                let mut pages = vec![self.core.hierarchie_espace(room, None).await?];
                let mut vus: Vec<String> = Vec::new();
                loop {
                    let Some(suivant) = pages
                        .last()
                        .and_then(|page| page.get("next_batch"))
                        .and_then(Value::as_str)
                        .filter(|suivant| !suivant.is_empty())
                        .map(str::to_owned)
                    else {
                        break;
                    };
                    // A repeated token (or an endless pagination) loops: stop
                    // rather than turning for ever.
                    if vus.iter().any(|connu| connu == &suivant) || vus.len() >= 100 {
                        break;
                    }
                    vus.push(suivant.clone());
                    pages.push(self.core.hierarchie_espace(room, Some(&suivant)).await?);
                }
                fusionner_hierarchie(pages)
            }
            Query::SpaceOverview => {
                let details = self.core.details_salon_complet(room).await?;
                let etats = self.core.etats(room, "m.room.member").await.unwrap_or_default();
                let invitations: Vec<Value> = etats
                    .iter()
                    .filter(|e| {
                        e.content.get("membership").and_then(Value::as_str) == Some("invite")
                    })
                    .map(|e| {
                        let nom = e
                            .content
                            .get("displayname")
                            .and_then(Value::as_str)
                            .filter(|n| !n.trim().is_empty())
                            .map(str::to_owned)
                            .unwrap_or_else(|| {
                                e.state_key
                                    .trim_start_matches('@')
                                    .split(':')
                                    .next()
                                    .unwrap_or(&e.state_key)
                                    .to_owned()
                            });
                        json!({ "userId": e.state_key, "displayName": nom })
                    })
                    .collect();
                let bibliotheque = self.space_board(room).await;
                let demandes = knock_requests(
                    &etats
                        .iter()
                        .map(|e| (e.state_key.clone(), e.content.clone()))
                        .collect::<Vec<_>>(),
                );
                let annuaire = self.core.visible_annuaire(room).await.ok();
                json!({
                    "demandes": demandes,
                    "annuaire": annuaire,
                    "space": room,
                    "moi": details.moi,
                    "niveau_etat": details.niveau_etat,
                    "niveau_invitation": details.niveau_invitation,
                    "gestion": details.moi >= details.niveau_etat,
                    "membres": details.membres,
                    "invitations": invitations,
                    "bibliotheque": bibliotheque,
                    "regle_acces": details.regle_acces,
                })
            }
            Query::SpaceLibrary => self.space_library(room).await?,
            Query::AddSpaceOptions => {
                // First space: `findSoundboardRoom` without an active space.
                // This reading creates no library.
                json!({ "migration_library": self.space_legacy_board().await })
            }
            Query::Admin => {
                json!({ "admins": self.core.admins_serveur().await?, "admin_room": self.core.salon_admin().await? })
            }
            Query::AdminAccounts => self.admin_accounts(room).await?,
            Query::AdminAdmission => self.admin_admission().await?,
            Query::AdminStats => self.admin_stats().await?,
            Query::AdminHealth => self.admin_health().await?,
            Query::AdminRooms => self.admin_rooms().await?,
            Query::AdminRecheck => {
                let ids: Vec<String> = term
                    .split(',')
                    .filter(|id| id.starts_with('@') && id.len() > 2)
                    .take(4096)
                    .map(str::to_owned)
                    .collect();
                json!({ "accounts": self.admin_recheck(&ids).await? })
            }
            Query::AdminSuspension => {
                json!({ "suspended": self.admin_suspension_status(term).await? })
            }
            Query::Ignored => serde_json::to_value(self.core.ignores().await?)?,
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
            Query::RoomSettings => self.room_settings(room).await?,
            Query::CleanDms => json!(self.clean_dms().await?),
            Query::LinkTarget => {
                let adresse = espaces::adresse_espace(term).map_err(|cle| anyhow::anyhow!(t(cle)))?;
                let apercu = self.core.apercu_acces(&adresse.adresse, adresse.via).await?;
                json!({ "room": apercu.id, "space": apercu.espace, "membership": apercu.adhesion })
            }
            Query::InviteRequests => {
                // Without published contacts, the member can ask for nothing: a
                // failure of this reading does not prevent seeing the requests.
                let (requests, contacts) =
                    tokio::join!(self.core.demandes_invitation(), self.core.contacts_admin_serveur());
                let contacts = contacts.unwrap_or_else(|error| {
                    log::warn!("[Sion][invitation] contacts du serveur illisibles : {error}");
                    Vec::new()
                });
                json!({ "requests": requests?, "contacts": contacts })
            }
        })
    }

    /// "All in one" join: the preview tells whether it is a space and whether
    /// access must be asked for. Without a preview (silent server, private
    /// room), try to join directly and let the server decide.
    async fn join_any(&self, adresse: espaces::AdresseEspace, raison: &str) -> Result<Value> {
        let apercu = self
            .core
            .apercu_acces(&adresse.adresse, adresse.via.clone())
            .await
            .ok();
        let espace = apercu.as_ref().is_some_and(|a| a.espace);
        let nom = apercu.as_ref().and_then(|a| a.nom.clone());
        let regle = apercu.as_ref().map(|a| a.regle.clone()).unwrap_or_default();
        let adhesion = apercu.as_ref().and_then(|a| a.adhesion.clone());
        let reponse = |id: String, knocked: bool, already: bool| {
            json!({ "room": id, "space": espace, "name": nom, "knocked": knocked, "already": already })
        };
        match (adhesion.as_deref(), &apercu) {
            (Some("join"), Some(a)) => return Ok(reponse(a.id.clone(), false, true)),
            (Some("knock"), Some(a)) => return Ok(reponse(a.id.clone(), true, true)),
            _ => {}
        }
        let invite = adhesion.as_deref() == Some("invite");
        let demander = || async {
            self.core
                .demander_acces(&adresse.adresse, adresse.via.clone(), Some(raison))
                .await
        };
        if !invite && regle == "knock" {
            return Ok(reponse(demander().await?, true, false));
        }
        let rejoint = if espace {
            self.core
                .rejoindre_espace(&adresse.adresse, adresse.via.clone())
                .await
        } else {
            self.core
                .rejoindre_avec_via(&adresse.adresse, adresse.via.clone())
                .await
        };
        match rejoint {
            Ok(id) => Ok(reponse(id, false, false)),
            // Reserved to the members of a space the user is not in: the rule
            // still allows asking.
            Err(_) if !invite && regle == "knock_restricted" => {
                Ok(reponse(demander().await?, true, false))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Everything the "Room settings" window reads: a single request per
    /// opening, so that the screen does not mix two rooms.
    async fn room_settings(&self, room: &str) -> Result<Value> {
        let details = self.core.details_salon_complet(room).await?;
        let power_levels = self.room_state(room, "m.room.power_levels").await;
        let join_rules = self.room_state(room, "m.room.join_rules").await;
        let history = self.room_state(room, "m.room.history_visibility").await;
        let alias = self.room_state(room, "m.room.canonical_alias").await;
        let encryption = self.room_state(room, "m.room.encryption").await;
        let create = self.room_state(room, "m.room.create").await;
        let versions = self.core.versions_salon(room).await.unwrap_or_default();
        let adhesions = details.adhesions.clone().unwrap_or_default();
        let banned: Vec<Value> = adhesions
            .iter()
            .filter(|etat| etat.content["membership"] == "ban")
            .map(|etat| {
                json!({
                    "userId": etat.state_key,
                    "displayName": etat.content["displayname"].as_str()
                        .filter(|nom| !nom.trim().is_empty())
                        .unwrap_or(&etat.state_key),
                    "reason": etat.content["reason"].as_str().unwrap_or_default(),
                })
            })
            .collect();
        let invited: Vec<Value> = adhesions
            .iter()
            .filter(|etat| etat.content["membership"] == "invite")
            .map(|etat| {
                json!({
                    "userId": etat.state_key,
                    "displayName": etat.content["displayname"].as_str()
                        .filter(|nom| !nom.trim().is_empty())
                        .unwrap_or(&etat.state_key),
                })
            })
            .collect();
        let me = self
            .core
            .client()
            .await
            .and_then(|client| client.user_id().map(ToString::to_string))
            .unwrap_or_default();
        let mut settings = serde_json::to_value(&details)?;
        settings["me"] = json!(me);
        settings["powerLevels"] = power_levels;
        settings["joinRule"] = json!(join_rules["join_rule"].as_str().unwrap_or("invite"));
        settings["allow"] = join_rules["allow"].clone();
        settings["historyVisibility"] = json!(history["history_visibility"].as_str().unwrap_or("shared"));
        settings["alias"] = json!(alias["alias"].as_str().unwrap_or_default());
        settings["encryption"] = json!(encryption["algorithm"].as_str());
        settings["roomVersion"] = json!(create["room_version"].as_str().unwrap_or_default());
        settings["roomType"] = json!(create["type"].as_str().unwrap_or_default());
        settings["bannis"] = json!(banned);
        settings["invitations"] = json!(invited);
        settings["demandes"] = json!(knock_requests(&adhesions_json(&adhesions)));
        // `null` when the server refuses to answer: the switch hides.
        settings["directory"] = json!(self.core.visible_annuaire(room).await.ok());
        settings["versions"] = serde_json::to_value(versions)?;
        Ok(settings)
    }

    /// Content of the state of a room with an empty key (join rule,
    /// thresholds…).
    async fn room_state(&self, room: &str, type_: &str) -> Value {
        self.core
            .etats(room, type_)
            .await
            .ok()
            .and_then(|etats| etats.into_iter().find(|etat| etat.state_key.is_empty()))
            .map(|etat| etat.content)
            .unwrap_or(Value::Null)
    }

    /// "Empty" direct messages: a joined one, without a voice participant,
    /// where the user is the only living member. Reading the rule here avoids
    /// leaving a conversation where someone still is.
    async fn clean_dms(&self) -> Result<Vec<Value>> {
        let me = self
            .core
            .client()
            .await
            .and_then(|client| client.user_id().map(ToString::to_string))
            .unwrap_or_default();
        if me.is_empty() {
            return Ok(Vec::new());
        }
        let candidates: Vec<Salon> = self
            .core
            .salons_actuels()
            .into_iter()
            .filter(|salon| {
                salon.is_dm
                    && !salon.is_space
                    && !salon.is_soundboard
                    && salon.membership == "join"
                    && salon.voice_users.is_empty()
            })
            .collect();
        let mut empty = Vec::new();
        for salon in candidates {
            let Ok(details) = self.core.details_salon(&salon.id).await else {
                continue;
            };
            // `details_salon` only returns the `join` members.
            if clean_dm_rule(
                salon.is_dm,
                salon.is_space,
                salon.is_soundboard,
                &salon.membership,
                salon.voice_users.len(),
                Some(&details.membres),
                &me,
            ) {
                empty.push(json!({ "room": salon.id, "name": salon.name }));
            }
        }
        Ok(empty)
    }

    /// MSC4323 suspension path (the account is encoded as one segment).
    fn admin_suspend_path(user: &str) -> String {
        let mut url = reqwest::Url::parse("https://unused.test/").unwrap();
        url.path_segments_mut().unwrap().push(user);
        format!(
            "/_matrix/client/unstable/uk.timedout.msc4323/admin/suspend{}",
            url.path()
        )
    }

    async fn require_admin_for_live(&self) -> Result<String> {
        let client = self
            .core
            .client()
            .await
            .context(t("gpui.ui.no_active_session"))?;
        let own = client.user_id().context("Compte indisponible")?.to_string();
        anyhow::ensure!(
            self.core.admins_serveur().await?.contains(&own),
            "Ce compte n'est pas administrateur du serveur"
        );
        Ok(own)
    }

    /// Light check: one REST request per known account, without a new command
    /// to the bot.
    async fn admin_recheck(&self, ids: &[String]) -> Result<Vec<Value>> {
        self.require_admin_for_live().await?;
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(8) {
            let responses = futures_util::future::join_all(chunk.iter().map(|id| async move {
                let path = Self::admin_suspend_path(id);
                let response = self.core.requete_admin("GET", &path, None, true).await;
                match response {
                    Ok(response) => {
                        let inactive = matches!(
                            response.corps["errcode"].as_str(),
                            Some("M_USER_DEACTIVATED" | "M_NOT_FOUND")
                        );
                        let suspended = if response.status == 200 {
                            response.corps["suspended"].as_bool()
                        } else {
                            None
                        };
                        json!({ "id": id, "inactive": inactive, "suspended": suspended })
                    }
                    Err(_) => json!({ "id": id }),
                }
            }))
            .await;
            out.extend(responses);
        }
        Ok(out)
    }

    async fn admin_suspension_status(&self, user: &str) -> Result<Option<bool>> {
        self.require_admin_for_live().await?;
        anyhow::ensure!(
            user.starts_with('@') && user.contains(':'),
            "Compte invalide"
        );
        let response = self
            .core
            .requete_admin("GET", &Self::admin_suspend_path(user), None, true)
            .await?;
        Ok(if response.status == 200 {
            response.corps["suspended"].as_bool()
        } else {
            None
        })
    }

    /// `force-demote` of the bot in each room, except direct messages, where
    /// the user is an administrator, then out of the administration room.
    async fn admin_force_demote(&self, user: &str) -> Result<Value> {
        let own = self.require_admin_for_live().await?;
        anyhow::ensure!(
            user.starts_with('@') && user.contains(':'),
            "Choisis un compte humain de ce serveur"
        );
        anyhow::ensure!(own != user, "Cette action sur ton propre compte n'est pas disponible ici");
        let admin_room = self.core.salon_admin().await?;
        let mut failures = Vec::new();
        for room in self.core.salons_actuels().iter().filter(|room| {
            room.membership == "join" && !room.is_dm && Some(&room.id) != admin_room.as_ref()
        }) {
            if self.core.details_salon(&room.id).await?.moi < 100 {
                continue;
            }
            if self
                .core
                .commande_admin(&format!("!admin users force-demote {user} {}", room.id))
                .await
                .is_err()
            {
                // Fallback: level 0 through a state event.
                if let Err(error) = self.core.changer_niveau(&room.id, user, 0).await {
                    failures.push(format!("{} : {error}", room.id));
                }
            }
        }
        if let Some(room) = &admin_room
            && let Err(error) = self
                .core
                .commande_admin(&format!("!admin users force-leave-room {user} {room}"))
                .await
            {
                failures.push(format!("{room} : {error}"));
            }
        Ok(json!({
            "reply": t("gpui.ui.administration_permissions_removed_in_the_server_room"),
            "partial_failures": failures,
        }))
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
                let action = text("action");
                // The demotion goes through `force-demote` of the bot in each
                // room, except direct messages, where the user is an
                // administrator, then through `force-leave-room` of the
                // administration room.
                result = if action == "demote" {
                    self.admin_force_demote(target).await?
                } else {
                    self.admin_account_action(target, action, room, fields.get("admission"))
                        .await?
                };
            }
            Mutation::PublishImport => result = self.publish_import(fields.clone()).await?,
            Mutation::Join => {
                result = json!({ "room": self.core.rejoindre_avec_via(target, vec![]).await? });
            }
            Mutation::JoinAny => {
                let adresse =
                    espaces::adresse_espace(target).map_err(|cle| anyhow::anyhow!(t(cle)))?;
                result = self.join_any(adresse, text("reason")).await?;
            }
            Mutation::Knock => {
                let adresse =
                    espaces::adresse_espace(target).map_err(|cle| anyhow::anyhow!(t(cle)))?;
                let salon = self
                    .core
                    .demander_acces(&adresse.adresse, adresse.via, Some(text("reason")))
                    .await?;
                result = json!({ "room": salon, "knocked": true });
            }
            Mutation::DirectoryVisibility => {
                self.core.publier_annuaire(room, flag("visible")).await?;
                result = json!({ "visible": flag("visible") });
            }
            Mutation::JoinSelection => {
                // One after the other: a room that fails does not prevent the
                // next ones, and the engine receives the `via` of the
                // `m.space.child` link for each membership.
                let rooms = fields
                    .get("rooms")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut joined = Vec::new();
                let mut failures = Vec::new();
                for entree in rooms {
                    let Some(room_id) = entree
                        .get("room")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                    else {
                        continue;
                    };
                    let via = entree
                        .get("via")
                        .and_then(Value::as_array)
                        .map(|via| {
                            via.iter()
                                .filter_map(Value::as_str)
                                .filter(|serveur| !serveur.is_empty())
                                .map(str::to_owned)
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let name = entree
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(room_id);
                    match self.core.rejoindre_avec_via(room_id, via).await {
                        Ok(id) => joined.push(id),
                        Err(error) => failures.push(json!({
                            "room": room_id,
                            "name": name,
                            "error": error.to_string(),
                        })),
                    }
                }
                result = json!({ "joined": joined, "failures": failures });
            }
            Mutation::Leave => {
                self.core.quitter(room).await?;
                result = json!({ "left": true });
            }
            Mutation::CreateRoom => {
                let created = self
                    .core
                    .creer_salon_dans(
                        text("name"),
                        flag("voice"),
                        flag("public"),
                        flag("encrypted"),
                        board,
                        flag("library"),
                    )
                    .await?;
                // Topic then icon: applied after the creation, without a
                // picture editor for a room.
                self.apply_new_room_details(&created, &fields).await?;
                result = json!({ "room": created });
            }
            Mutation::CreateSpace => {
                result = self.space_create(&fields).await?;
            }
            Mutation::DirectMessage => {
                result = json!({ "room": self.core.mp_avec(target).await? });
            }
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
                // A Sion signal, not a Matrix kick: an admin can remove another
                // admin, and a creator (infinite level) counts as 100. The
                // clients that receive it only require 50.
                anyhow::ensure!(
                    details.moi >= 50 && details.moi >= target_power.min(100),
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
                // An account created in the browser has no password here.
                let password = fields.get("password").and_then(Value::as_str);
                result = json!({ "key": self.core.amorcer(password).await? });
            }
            Mutation::RecoveryKey => {
                result = json!({ "key": self.core.nouvelle_cle_recuperation().await? });
            }
            Mutation::Ignore => self.core.ignorer(target).await?,
            Mutation::Unignore => self.core.ne_plus_ignorer(target).await?,
            Mutation::Poll => {
                let options = fields
                    .get("answers")
                    .and_then(Value::as_array)
                    .map(|answers| {
                        answers
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|answer| !answer.is_empty())
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                anyhow::ensure!(
                    (2..=12).contains(&options.len()),
                    t("gpui.ui.the_poll_must_have_between_2_and_12_answers")
                );
                // A poll without an answer keeps `max_selections` at one, as the
                // reference client does when the box is unchecked.
                let max = if flag("multiple") {
                    options.len() as u32
                } else {
                    1
                };
                self.core
                    .creer_sondage(
                        room,
                        text("question"),
                        &options,
                        flag("secret"),
                        max,
                        fields.get("ends_ts").and_then(Value::as_i64),
                    )
                    .await?;
            }
            Mutation::Vote => {
                let answers = fields
                    .get("answers")
                    .and_then(Value::as_array)
                    .map(|answers| {
                        answers
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                // An empty list retracts the vote; the core keeps one response
                // event per sender, so there is no incremental state to send.
                self.core.voter(room, target, &answers).await?;
            }
            Mutation::EndPoll => {
                self.core.clore_sondage(room, target).await?;
            }
            Mutation::AdminCommand => {
                result = json!({ "reply": self.core.commande_admin(text("command")).await? });
            }
            Mutation::EditSound => {
                // Same rule as when adding: mandatory name, limited length.
                let name = crate::imports::published_name(false, text("name"))?;
                self.core
                    .modifier_son_dans(
                        board,
                        target,
                        &name,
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
                let name = crate::imports::published_name(true, text("name"))?;
                self.core
                    .modifier_meme_dans(
                        board,
                        target,
                        &name,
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
            Mutation::SpaceJoin => {
                let via = fields
                    .get("via")
                    .and_then(Value::as_array)
                    .map(|via| {
                        via.iter()
                            .filter_map(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                result = json!({ "room": self.core.rejoindre_avec_via(target, via).await? });
            }
            Mutation::AddSpaceJoin => {
                // Raw input accepted in `target`, otherwise `address`: the
                // decoding is local (no GET on the received link).
                let entree = if target.trim().is_empty() {
                    text("address")
                } else {
                    target
                };
                let adresse =
                    espaces::adresse_espace(entree).map_err(|cle| anyhow::anyhow!(t(cle)))?;
                result = json!({
                    "space": self.core.rejoindre_espace(&adresse.adresse, adresse.via).await?
                });
            }
            Mutation::SpaceUnlink => {
                self.space_unlink_room(room, target).await?;
            }
            Mutation::SpaceLink => {
                self.space_link_room(room, target, flag("public")).await?;
            }
            Mutation::SpaceCreateRoom => {
                let salon = self
                    .core
                    .creer_salon_dans(
                        text("name").trim(),
                        flag("voice"),
                        flag("public"),
                        flag("encrypted"),
                        Some(room),
                        false,
                    )
                    .await?;
                let commun = flag("public");
                self.space_link_room(room, &salon, commun).await?;
                self.apply_new_room_details(&salon, &fields).await?;
                let failures = if commun {
                    self.space_invite_members(room, &salon).await
                } else {
                    Vec::new()
                };
                result = json!({ "room": salon, "failures": failures });
            }
            Mutation::SpaceRole => {
                self.space_details_gestion(room).await?;
                let niveau = fields["level"].as_i64().unwrap_or_default();
                self.core.changer_niveau(room, target, niveau).await?;
                let mut failures = 0u64;
                for enfant in self.space_hierarchy(room).await? {
                    let id = enfant
                        .get("room_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if id.is_empty() || id == room {
                        continue;
                    }
                    if enfant.get("room_type").and_then(Value::as_str) == Some("m.space") {
                        continue;
                    }
                    let regle = enfant.get("join_rule").and_then(Value::as_str);
                    let commun = regle == Some("public")
                        || (regle == Some("restricted")
                            && enfant
                                .get("allowed_room_ids")
                                .and_then(Value::as_array)
                                .is_some_and(|ids| {
                                    ids.iter().any(|id| id.as_str() == Some(room))
                                }));
                    if !commun {
                        continue;
                    }
                    if self
                        .core
                        .changer_niveau(id, target, niveau)
                        .await
                        .is_err()
                    {
                        failures += 1;
                    }
                }
                result = json!({ "failures": failures });
            }
            Mutation::SpaceInvite => {
                self.core.inviter(room, target).await?;
            }
            Mutation::SpaceEdit => {
                self.space_details_gestion(room).await?;
                anyhow::ensure!(
                    !text("name").trim().is_empty(),
                    t("spaces.nameRequired")
                );
                self.core.renommer_salon(room, text("name").trim()).await?;
                self.core.changer_sujet(room, text("topic")).await?;
            }
            Mutation::SpaceLibraryCreate => {
                result = self.space_library_create(room).await?;
            }
            Mutation::SpaceLibraryInvite => {
                let utilisateur = text("user");
                result = self
                    .space_library_invite(room, (!utilisateur.is_empty()).then_some(utilisateur))
                    .await?;
            }
            Mutation::SpaceLibraryModerate => {
                self.space_library_moderate(
                    room,
                    target,
                    text("action"),
                    text("reason").trim(),
                )
                .await?;
            }
            Mutation::SpaceLeave => {
                let selection: Vec<String> = fields
                    .get("rooms")
                    .and_then(Value::as_array)
                    .map(|ids| {
                        ids.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let mut echecs = Vec::new();
                for salon in &selection {
                    if self.core.quitter(salon).await.is_err() {
                        echecs.push(salon.clone());
                    }
                }
                anyhow::ensure!(
                    echecs.is_empty(),
                    crate::i18n::args(
                        "spaces.leaveRoomsFailed",
                        &[("rooms", echecs.join(", "))]
                    )
                );
                // The space stays joined as long as a room could not be left.
                if let Err(error) = self.core.quitter(room).await {
                    return Err(anyhow::anyhow!("{} : {error}", t("spaces.leaveSpaceFailed")));
                }
                result = json!({ "left": selection.len(), "space": room });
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
            Mutation::RoomEdit => {
                self.core.renommer_salon(room, text("name")).await?;
                self.core.changer_sujet(room, text("topic")).await?;
            }
            Mutation::RoomJoinRule => {
                match text("rule") {
                    "public" => self.core.changer_regle_acces(room, true).await?,
                    "invite" => self.core.changer_regle_acces(room, false).await?,
                    // A restricted room is neither public nor on invitation:
                    // the core only knows these two cases, so the state is sent
                    // as it is with the allowed space (`allow`).
                    //
                    // `knock`: anyone can ask, a moderator accepts (invitation)
                    // or refuses. `knock_restricted`: the members of the space
                    // enter directly, the others on request.
                    rule @ ("restricted" | "knock" | "knock_restricted") => {
                        let mut content = json!({ "join_rule": rule });
                        if rule != "knock" {
                            let allow: Vec<Value> = fields["allow"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|space| json!({ "type": "m.room_membership", "room_id": space }))
                                .collect();
                            anyhow::ensure!(!allow.is_empty(), t("gpui.ui.restricted_needs_a_space"));
                            content["allow"] = allow.into();
                        }
                        self.core
                            .envoyer_etat(room, "m.room.join_rules", "", content)
                            .await?;
                    }
                    other => anyhow::bail!(format!("règle d'accès inconnue : {other}")),
                }
            }
            Mutation::RoomHistory => {
                let value = text("value");
                anyhow::ensure!(
                    matches!(value, "shared" | "invited" | "joined"),
                    t("gpui.ui.unknown_history_visibility")
                );
                self.core
                    .envoyer_etat(
                        room,
                        "m.room.history_visibility",
                        "",
                        json!({ "history_visibility": value }),
                    )
                    .await?;
            }
            Mutation::RoomPowerLevels => {
                // The complete state is read again: sending a partial content
                // would erase the levels of the other members.
                let mut content = self.room_state(room, "m.room.power_levels").await;
                if !content.is_object() {
                    content = json!({});
                }
                let level = fields["level"].as_i64().unwrap_or_default();
                if let Some(key) = fields["key"].as_str() {
                    match key.split_once('.') {
                        Some(("events", event)) => {
                            if !content["events"].is_object() {
                                content["events"] = json!({});
                            }
                            content["events"][event] = json!(level);
                        }
                        _ => content[key] = json!(level),
                    }
                } else if let Some(user) = fields["user"].as_str() {
                    if !content["users"].is_object() {
                        content["users"] = json!({});
                    }
                    content["users"][user] = json!(level);
                }
                self.core
                    .envoyer_etat(room, "m.room.power_levels", "", content)
                    .await?;
            }
            Mutation::RoomEncryption => {
                anyhow::ensure!(flag("confirmed"), t("gpui.ui.encryption_needs_confirmation"));
                self.core
                    .envoyer_etat(
                        room,
                        "m.room.encryption",
                        "",
                        json!({ "algorithm": "m.megolm.v1.aes-sha2" }),
                    )
                    .await?;
            }
            Mutation::RoomAlias => {
                let alias = fields["alias"].as_str().unwrap_or_default().trim().to_owned();
                let publie = (!alias.is_empty()).then_some(alias.as_str());
                if let Err(error) = self.core.publier_alias_salon(room, publie).await {
                    {
                        let pris = match &error {
                            sion_matrix::Erreur::Matrix(matrix) => matrix
                                .client_api_error_kind()
                                .is_some_and(|kind| format!("{kind:?}").contains("RoomInUse")),
                            _ => false,
                        };
                        anyhow::ensure!(!pris, t("gpui.roomAliasTaken"));
                    }
                    return Err(error.into());
                }
            }
            Mutation::InviteRequest => {
                let optional = |key: &str| Some(text(key)).filter(|value| !value.trim().is_empty());
                let (room, event) = self
                    .core
                    .demander_invitation(
                        text("body"),
                        text("room_name"),
                        optional("space"),
                        optional("space_name"),
                        optional("note"),
                    )
                    .await?;
                log::info!("[Sion][invitation] demande envoyée aux admins du serveur");
                result = json!({ "room": room, "event": event });
            }
            Mutation::InviteReply => {
                let link = Some(text("link")).filter(|link| !link.is_empty());
                let note = Some(text("note")).filter(|note| !note.trim().is_empty());
                let event = self
                    .core
                    .repondre_demande(room, target, text("body"), link, fields["expire"].as_i64(), note)
                    .await?;
                log::info!(
                    "[Sion][invitation] demande {} : {}",
                    if link.is_some() { "lien envoyé" } else { "refusée" },
                    room
                );
                result = json!({ "event": event });
            }
        }
        Ok(result)
    }

    /// Server of the account: invitation link, `via` of the attachments.
    async fn space_server(&self) -> Result<String> {
        Ok(self
            .core
            .client()
            .await
            .context(t("gpui.ui.no_active_session"))?
            .user_id()
            .context(t("gpui.ui.user_unavailable"))?
            .server_name()
            .to_string())
    }

    async fn space_user(&self) -> Result<String> {
        Ok(self
            .core
            .client()
            .await
            .context(t("gpui.ui.no_active_session"))?
            .user_id()
            .context(t("gpui.ui.user_unavailable"))?
            .to_string())
    }

    /// Historical library of the server (`findSoundboardRoom` without an active
    /// space): alias `#soundboard:<domain>` resolved, never created.
    async fn space_legacy_board(&self) -> Option<String> {
        self.core.salon_soundboard().await.ok().flatten()
    }

    /// Creation of a space with migration of the chosen rooms, safe resumption
    /// and cropped logo. `partial_failures` lets the caller resume with
    /// `created_space` without creating the space again.
    async fn space_create(&self, fields: &Value) -> Result<Value> {
        let texte = |cle: &str| fields.get(cle).and_then(Value::as_str).unwrap_or_default();
        let nom = texte("name").trim();
        let sujet = texte("topic");
        let publique = fields
            .get("public")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Validate everything before the creation: an invalid payload must
        // neither leave an orphan space, nor force a second attempt to create
        // it again.
        let mut migration: Vec<String> = Vec::new();
        let mut vus = std::collections::HashSet::new();
        for entree in fields
            .get("migration_rooms")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = entree
                .as_str()
                .map(str::trim)
                .filter(|id| id.starts_with('!'))
            else {
                continue;
            };
            if vus.insert(id.to_owned()) {
                migration.push(id.to_owned());
            }
        }
        let bibliotheque = match fields.get("migration_library") {
            None | Some(Value::Null) => None,
            Some(Value::String(id)) if id.trim().is_empty() => None,
            Some(Value::String(id)) if id.trim().starts_with('!') => Some(id.trim().to_owned()),
            Some(_) => return Err(anyhow::anyhow!(t("spaces.notSpace"))),
        };
        let logo = match fields.get("logo_jpeg") {
            None | Some(Value::Null) => None,
            Some(Value::Array(octets)) if octets.is_empty() => None,
            Some(Value::Array(octets)) => {
                let octets = octets
                    .iter()
                    .map(|octet| {
                        octet
                            .as_u64()
                            .filter(|octet| *octet <= u8::MAX as u64)
                            .map(|octet| octet as u8)
                            .ok_or_else(|| anyhow::anyhow!(t("gpui.ui.image_unreadable")))
                    })
                    .collect::<Result<Vec<u8>>>()?;
                espaces::logo_jpeg(&octets).map_err(|cle| anyhow::anyhow!(t(cle)))?;
                Some(octets)
            }
            Some(_) => return Err(anyhow::anyhow!(t("gpui.ui.image_unreadable"))),
        };
        let moi = self.space_user().await?;
        let reponse = match fields
            .get("created_space")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            Some(id) => {
                anyhow::ensure!(id.starts_with('!'), t("spaces.notSpace"));
                // The ID to resume must still designate a space the user
                // manages.
                let creation = self.core.etats(id, "m.room.create").await?;
                let est_espace = creation.iter().any(|etat| {
                    etat.state_key.is_empty()
                        && etat.content.get("type").and_then(Value::as_str) == Some("m.space")
                });
                anyhow::ensure!(est_espace, t("spaces.notSpace"));
                self.space_details_gestion(id).await?;
                id.to_owned()
            }
            None => {
                anyhow::ensure!(!nom.is_empty(), t("spaces.nameRequired"));
                self.core.creer_espace(nom, sujet, publique).await?
            }
        };
        let mut failures: Vec<String> = Vec::new();
        // Chosen rooms: read the rule before the members, and create no room
        // again.
        let mut salons = Vec::new();
        for id in &migration {
            if id == &reponse {
                continue;
            }
            let publique_salon = self
                .space_join_rule(id)
                .await
                .and_then(|regle| {
                    regle
                        .get("join_rule")
                        .and_then(Value::as_str)
                        .map(|regle| regle == "public")
                })
                .unwrap_or(false);
            let membres = if publique_salon {
                match self.core.details_salon(id).await {
                    Ok(details) => details
                        .membres
                        .into_iter()
                        .map(|membre| membre.user_id)
                        .collect(),
                    Err(error) => {
                        // Without the list, the invitations will be missing:
                        // say so without undoing the creation already done.
                        failures.push(format!("{id} : {error}"));
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            };
            salons.push(espaces::SalonMigration {
                salon: id.clone(),
                public: publique_salon,
                membres,
            });
        }
        let mut bibliotheque_migration = None;
        if let Some(id) = &bibliotheque
            && id != &reponse {
                let membres = match self.core.details_salon(id).await {
                    Ok(details) => details
                        .membres
                        .into_iter()
                        .map(|membre| membre.user_id)
                        .collect(),
                    Err(error) => {
                        failures.push(format!("{id} : {error}"));
                        Vec::new()
                    }
                };
                bibliotheque_migration = Some(espaces::SalonMigration {
                    salon: id.clone(),
                    public: false,
                    membres,
                });
            }
        let plan = espaces::plan_migration(&salons, bibliotheque_migration.as_ref(), &moi);
        for salon in &plan.liens {
            let commun = salons
                .iter()
                .find(|salon_migration| &salon_migration.salon == salon)
                .is_some_and(|salon_migration| salon_migration.public);
            if let Err(error) = self.space_link_room(&reponse, salon, commun).await {
                failures.push(format!("{salon} : {error}"));
            }
        }
        // Historical library: reuse `space_link_room` and the `com.sion.space`
        // state, never create a board again.
        if let Some(id) = bibliotheque_migration.as_ref() {
            let id = &id.salon;
            let mut liee = self.space_board(&reponse).await.as_deref() == Some(id.as_str());
            if !liee {
                match self.core.details_salon(&reponse).await {
                    Err(error) => failures.push(format!("{id} : {error}")),
                    Ok(details) if details.moi < 100 => {
                        failures.push(format!("{id} : {}", t("spaces.libraryAdminOnly")));
                    }
                    Ok(_) => match self.space_link_room(&reponse, id, true).await {
                        Ok(()) => match self
                            .core
                            .envoyer_etat(
                                &reponse,
                                "com.sion.space",
                                "",
                                json!({ "board_room_id": id }),
                            )
                            .await
                        {
                            Ok(()) => liee = true,
                            Err(error) => failures.push(format!("{id} : {error}")),
                        },
                        Err(error) => failures.push(format!("{id} : {error}")),
                    },
                }
            }
            if liee {
                for membre in self.space_invite_members(&reponse, id).await {
                    failures.push(format!("invitation {membre}"));
                }
            }
        }
        // Invitations to the space: members of the public rooms and of the
        // reused library, except oneself, without duplicates. A user already
        // joined or invited is not a failure (resumption).
        let etats = match self.core.etats(&reponse, "m.room.member").await {
            Ok(etats) => etats,
            Err(error) => {
                failures.push(format!("{} : {error}", t("gpui.spaceMembersUnreadable")));
                Vec::new()
            }
        };
        let (invitations, bannis) = espaces::invitations_apres_creation(&etats, &plan.invitations);
        for membre in bannis {
            failures.push(format!("{membre} : {}", t("gpui.spaceMemberBanned")));
        }
        for membre in &invitations {
            if let Err(error) = self.core.inviter(&reponse, membre).await {
                let present = self
                    .core
                    .details_salon(&reponse)
                    .await
                    .map(|details| {
                        details
                            .membres
                            .iter()
                            .any(|membre_salon| &membre_salon.user_id == membre)
                    })
                    .unwrap_or(false);
                if !present {
                    failures.push(format!("{membre} : {error}"));
                }
            }
        }
        if let Some(logo) = logo {
            let mime = crate::image_crop::mime(&logo);
            if let Err(error) = self
                .core
                .changer_avatar_salon(&reponse, logo, mime)
                .await
            {
                failures.push(format!("logo : {error}"));
            }
        }
        Ok(Self::space_create_payload(&reponse, failures))
    }

    /// Return contract after `creer_espace`: the ID is always returned, even
    /// when the rest fails, so that the UI resumes without creating again.
    fn space_create_payload(space: &str, failures: Vec<String>) -> Value {
        json!({ "space": space, "partial_failures": failures })
    }

    /// Library room designated by `com.sion.space`.
    async fn space_board(&self, espace: &str) -> Option<String> {
        self.core
            .etats(espace, "com.sion.space")
            .await
            .ok()?
            .into_iter()
            .find(|etat| etat.state_key.is_empty())
            .and_then(|etat| {
                etat
                    .content
                    .get("board_room_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
    }

    async fn space_join_rule(&self, salon: &str) -> Option<Value> {
        self.core
            .etats(salon, "m.room.join_rules")
            .await
            .ok()?
            .into_iter()
            .find(|etat| etat.state_key.is_empty())
            .map(|etat| etat.content)
    }

    /// Rights to manage the space.
    async fn space_details_gestion(&self, espace: &str) -> Result<DetailsSalon> {
        let details = self.core.details_salon(espace).await?;
        anyhow::ensure!(
            details.moi >= details.niveau_etat,
            t("spaces.permissionDenied")
        );
        Ok(details)
    }

    /// Complete hierarchy, following the pages.
    async fn space_hierarchy(&self, espace: &str) -> Result<Vec<Value>> {
        let mut rooms: std::collections::HashMap<String, Value> = Default::default();
        let mut pages: std::collections::HashSet<String> = Default::default();
        let mut suivant: Option<String> = None;
        loop {
            let page = self.core.hierarchie_espace(espace, suivant.as_deref()).await?;
            for room in page.get("rooms").and_then(Value::as_array).into_iter().flatten() {
                if let Some(id) = room.get("room_id").and_then(Value::as_str) {
                    rooms.insert(id.to_owned(), room.clone());
                }
            }
            suivant = page
                .get("next_batch")
                .and_then(Value::as_str)
                .map(str::to_owned);
            match &suivant {
                Some(batch) if !pages.insert(batch.clone()) => {
                    return Err(anyhow::anyhow!(t("spaces.hierarchyIncomplete")));
                }
                Some(_) => {}
                None => break,
            }
        }
        Ok(rooms.into_values().collect())
    }

    /// Topic and icon of a room that has just been created. The creation form
    /// does not open the crop editor: the chosen picture is uploaded as it is
    /// after the creation.
    async fn apply_new_room_details(&self, salon: &str, fields: &Value) -> Result<()> {
        let topic = fields
            .get("topic")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|topic| !topic.is_empty());
        if let Some(topic) = topic {
            self.core.changer_sujet(salon, topic).await?;
        }
        if let Some(encoded) = fields
            .get("avatar")
            .and_then(Value::as_str)
            .filter(|encoded| !encoded.is_empty())
        {
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .context(t("gpui.ui.image_unreadable"))?;
            let mime = fields
                .get("avatar_mime")
                .and_then(Value::as_str)
                .filter(|mime| mime.starts_with("image/"))
                .unwrap_or("image/png");
            self.core.changer_avatar_salon(salon, bytes, mime).await?;
        }
        Ok(())
    }

    /// Attaches a room, with `via` and `m.space.parent`.
    async fn space_link_room(&self, espace: &str, salon: &str, commun: bool) -> Result<()> {
        self.space_details_gestion(espace).await?;
        let mut regle = self.space_join_rule(salon).await;
        let debut = std::time::Instant::now();
        // A brand new room may come before its state in /sync.
        while regle.is_none() && debut.elapsed() < std::time::Duration::from_secs(20) {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            regle = self.space_join_rule(salon).await;
        }
        if commun && !space_common_rule(regle.as_ref(), espace) {
            return Err(anyhow::anyhow!(t("spaces.privateRoom")));
        }
        // A public room attached to a team becomes reserved to its members.
        if commun
            && regle
                .as_ref()
                .and_then(|r| r.get("join_rule"))
                .and_then(Value::as_str)
                == Some("public")
        {
            self.core
                .envoyer_etat(
                    salon,
                    "m.room.join_rules",
                    "",
                    json!({ "join_rule": "restricted",
                            "allow": [{ "type": "m.room_membership", "room_id": espace }] }),
                )
                .await?;
        }
        let via = vec![self.space_server().await?];
        self.core
            .envoyer_etat(
                salon,
                "m.space.parent",
                espace,
                json!({ "via": via, "canonical": true }),
            )
            .await?;
        self.core
            .envoyer_etat(
                espace,
                "m.space.child",
                salon,
                json!({ "via": via, "suggested": commun }),
            )
            .await?;
        Ok(())
    }

    /// Detaches a room, common access included.
    async fn space_unlink_room(&self, espace: &str, salon: &str) -> Result<()> {
        self.space_details_gestion(espace).await?;
        if let Some(regle) = self.space_join_rule(salon).await {
            let publique = regle.get("join_rule").and_then(Value::as_str) == Some("public");
            if space_common_rule(Some(&regle), espace) && !publique
                && let Some(allow) = regle.get("allow").and_then(Value::as_array) {
                    let filtre: Vec<Value> = allow
                        .iter()
                        .filter(|entree| {
                            !(entree.get("type").and_then(Value::as_str)
                                == Some("m.room_membership")
                                && entree.get("room_id").and_then(Value::as_str) == Some(espace))
                        })
                        .cloned()
                        .collect();
                    let contenu = if filtre.is_empty() {
                        json!({ "join_rule": "invite" })
                    } else {
                        let mut regle = regle.clone();
                        regle["allow"] = json!(filtre);
                        regle
                    };
                    self.core
                        .envoyer_etat(salon, "m.room.join_rules", "", contenu)
                        .await?;
                }
        }
        self.core
            .envoyer_etat(salon, "m.space.parent", espace, json!({}))
            .await?;
        self.core
            .envoyer_etat(espace, "m.space.child", salon, json!({}))
            .await?;
        Ok(())
    }

    /// Invites the members of the space.
    async fn space_invite_members(&self, espace: &str, salon: &str) -> Vec<String> {
        let Ok(details) = self.core.details_salon(espace).await else {
            return Vec::new();
        };
        let me = self.space_user().await.unwrap_or_default();
        let mut echecs = Vec::new();
        for membre in details.membres {
            if membre.user_id == me {
                continue;
            }
            if self.core.inviter(salon, &membre.user_id).await.is_err() {
                // Already a member: a useless invitation is not a failure.
                let present = self
                    .core
                    .details_salon(salon)
                    .await
                    .map(|details| {
                        details
                            .membres
                            .iter()
                            .any(|m| m.user_id == membre.user_id)
                    })
                    .unwrap_or(false);
                if !present {
                    echecs.push(membre.user_id);
                }
            }
        }
        echecs
    }

    /// State of the library of the space.
    async fn space_library(&self, espace: &str) -> Result<Value> {
        let details = self.core.details_salon(espace).await?;
        let administrateur = details.moi >= 100;
        let vide = |administrateur: bool, salon: Value| {
            json!({ "salon": salon, "administrateur": administrateur, "peutInviter": false,
                    "membres": [], "invitations": [], "manquants": [], "exclus": [] })
        };
        let Some(salon) = self.space_board(espace).await else {
            return Ok(vide(administrateur, Value::Null));
        };
        anyhow::ensure!(
            salon.starts_with('!') && salon != espace,
            t("spaces.libraryUnavailable")
        );
        let equipe = self.core.details_salon_complet(espace).await?;
        let salle = self.core.details_salon_complet(&salon).await?;
        let adhesions = salle.adhesions.clone().unwrap_or_default();
        let pouvoirs = self
            .core
            .etats(&salon, "m.room.power_levels")
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|etat| etat.state_key.is_empty())
            .map(|etat| etat.content)
            .unwrap_or(Value::Null);
        let seuil = |cle: &str, defaut: i64| {
            pouvoirs.get(cle).and_then(Value::as_i64).unwrap_or(defaut)
        };
        let utilisateurs = pouvoirs.get("users").and_then(Value::as_object);
        let par_defaut = seuil("users_default", 0);
        let me = self.space_user().await.unwrap_or_default();
        let inscrit = salle.membres.iter().any(|m| m.user_id == me);
        let peut_inviter = administrateur && inscrit && salle.moi >= seuil("invite", 0);
        let seuil_expulsion = seuil("kick", 50);
        let seuil_bannissement = seuil("ban", 50);
        let profils: std::collections::HashMap<&str, &str> = equipe
            .membres
            .iter()
            .map(|m| (m.user_id.as_str(), m.display_name.as_str()))
            .collect();
        let presents: std::collections::HashSet<&str> =
            salle.membres.iter().map(|m| m.user_id.as_str()).collect();
        let niveau_de = |id: &str| {
            utilisateurs
                .and_then(|users| users.get(id))
                .and_then(Value::as_i64)
                .unwrap_or(par_defaut)
        };
        let membre = |id: &str, contenu: Option<&Value>| {
            let nom = contenu
                .and_then(|c| c.get("displayname"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|nom| !nom.is_empty())
                .map(str::to_owned)
                .or_else(|| profils.get(id).map(|nom| (*nom).to_owned()))
                .unwrap_or_else(|| id.to_owned());
            json!({ "userId": id, "displayName": nom, "powerLevel": niveau_de(id) })
        };
        let moderable = |niveau: i64, seuil: i64| {
            inscrit && niveau != i64::MIN && salle.moi >= seuil && salle.moi > niveau
        };
        let mut invitations = Vec::new();
        let mut exclus = Vec::new();
        let mut statuts: std::collections::HashMap<&str, &str> = Default::default();
        for entree in &adhesions {
            let membership = entree
                .content
                .get("membership")
                .and_then(Value::as_str)
                .unwrap_or_default();
            statuts.insert(entree.state_key.as_str(), membership);
            if membership == "invite" && !presents.contains(entree.state_key.as_str()) {
                invitations.push(membre(&entree.state_key, Some(&entree.content)));
            } else if membership == "ban"
                || (membership == "leave"
                    && entree
                        .sender
                        .as_deref()
                        .is_some_and(|sender| sender != entree.state_key))
            {
                let banni = membership == "ban";
                let mut entree_json = membre(&entree.state_key, Some(&entree.content));
                let niveau = entree_json["powerLevel"].as_i64().unwrap_or_default();
                entree_json["banni"] = json!(banni);
                let moderateur = if entree.state_key == me {
                    false
                } else {
                    let seuil = seuil_expulsion.max(seuil_bannissement);
                    inscrit && salle.moi >= seuil && salle.moi > niveau
                };
                entree_json["peutRetablir"] = json!(peut_inviter && (!banni || moderateur));
                exclus.push(entree_json);
            }
        }
        let exclus_ids: std::collections::HashSet<String> = exclus
            .iter()
            .filter_map(|m| m.get("userId").and_then(Value::as_str).map(str::to_owned))
            .collect();
        let mut manquants = Vec::new();
        for membre_equipe in &equipe.membres {
            let id = membre_equipe.user_id.as_str();
            if presents.contains(id) || exclus_ids.contains(id) {
                continue;
            }
            if matches!(statuts.get(id).copied(), Some("join" | "invite" | "ban")) {
                continue;
            }
            manquants.push(membre(id, None));
        }
        let mut membres = Vec::new();
        for entree in &salle.membres {
            let mut entree_json = membre(&entree.user_id, None);
            entree_json["peutExpulser"] = json!(entree.user_id != me
                && moderable(entree.power_level, seuil_expulsion));
            entree_json["peutBannir"] = json!(entree.user_id != me
                && moderable(entree.power_level, seuil_bannissement));
            membres.push(entree_json);
        }
        let trier = |liste: &mut Vec<Value>| {
            liste.sort_by(|a, b| {
                let cle = |v: &Value| {
                    (
                        v.get("displayName")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_lowercase(),
                        v.get("userId")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    )
                };
                cle(a).cmp(&cle(b))
            });
        };
        trier(&mut invitations);
        trier(&mut exclus);
        trier(&mut manquants);
        trier(&mut membres);
        Ok(json!({
            "salon": salon,
            "administrateur": administrateur,
            "peutInviter": peut_inviter,
            "membres": membres,
            "invitations": invitations,
            "manquants": manquants,
            "exclus": exclus,
        }))
    }

    /// Creation of the library.
    async fn space_library_create(&self, espace: &str) -> Result<Value> {
        let details = self.core.details_salon(espace).await?;
        anyhow::ensure!(
            details.moi >= 100,
            t("spaces.libraryAdminOnly")
        );
        if let Some(ancien) = self.space_board(espace).await {
            let resultat = self.space_library_invite(espace, None).await?;
            return Ok(json!({ "room": ancien, "already": true,
                              "invited": resultat["invited"], "failures": resultat["failures"] }));
        }
        let salon = self
            .core
            .creer_salon_dans(
                "Soundboard & Memeboard",
                false,
                true,
                false,
                Some(espace),
                true,
            )
            .await?;
        self.space_link_room(espace, &salon, true).await?;
        self.core
            .envoyer_etat(espace, "com.sion.space", "", json!({ "board_room_id": salon }))
            .await?;
        let failures = self.space_invite_members(espace, &salon).await;
        let invited = details.membres.len().saturating_sub(1).saturating_sub(failures.len());
        Ok(json!({ "room": salon, "already": false, "invited": invited, "failures": failures }))
    }

    /// Invites the missing members of the library.
    async fn space_library_invite(&self, espace: &str, utilisateur: Option<&str>) -> Result<Value> {
        let acces = self.space_library(espace).await?;
        let salon = acces["salon"]
            .as_str()
            .map(str::to_owned)
            .context(t("spaces.libraryUnavailable"))?;
        anyhow::ensure!(acces["peutInviter"] == true, t("spaces.permissionDenied"));
        let cibles: Vec<String> = acces["manquants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m.get("userId").and_then(Value::as_str).map(str::to_owned))
            .filter(|id| utilisateur.is_none_or(|cible| cible == id))
            .collect();
        if utilisateur.is_some() && cibles.is_empty() {
            return Err(anyhow::anyhow!(t("spaces.libraryChanged")));
        }
        let mut failures = Vec::new();
        let mut invited = 0u64;
        for cible in cibles {
            if self.core.inviter(&salon, &cible).await.is_ok() {
                invited += 1;
            } else {
                failures.push(cible);
            }
        }
        Ok(json!({ "invited": invited, "failures": failures }))
    }

    /// Kick, ban or restoration in the library.
    async fn space_library_moderate(
        &self,
        espace: &str,
        cible: &str,
        action: &str,
        raison: &str,
    ) -> Result<()> {
        let acces = self.space_library(espace).await?;
        let salon = acces["salon"]
            .as_str()
            .map(str::to_owned)
            .context(t("spaces.libraryUnavailable"))?;
        let liste = if action == "retablir" {
            "exclus"
        } else {
            "membres"
        };
        let entree = acces[liste]
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m.get("userId").and_then(Value::as_str) == Some(cible))
            .context(t("spaces.permissionDenied"))?;
        let autorise = match action {
            "retablir" => entree.get("peutRetablir").and_then(Value::as_bool),
            "bannir" => entree.get("peutBannir").and_then(Value::as_bool),
            _ => entree.get("peutExpulser").and_then(Value::as_bool),
        }
        .unwrap_or(false);
        anyhow::ensure!(autorise, t("spaces.permissionDenied"));
        let raison = (!raison.is_empty()).then_some(raison);
        match action {
            "expulser" => self.core.expulser(&salon, cible, raison).await?,
            "bannir" => self.core.bannir(&salon, cible, raison).await?,
            "retablir" => {
                if entree.get("banni").and_then(Value::as_bool) == Some(true) {
                    self.core.debannir(&salon, cible).await?;
                }
                self.core.inviter(&salon, cible).await?;
            }
            _ => return Err(anyhow::anyhow!(t("spaces.permissionDenied"))),
        }
        Ok(())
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
        let room = board.clone().or(legacy);
        // Deleted cards whose file stayed on the server (another client, a
        // member without administration rights): cleaned in the background,
        // once per board and per session, administrators only.
        if let Some(id) = room.clone() {
            let core = self.core.clone();
            self.runtime.spawn(async move {
                if let Err(error) = core.nettoyer_restes_dans(Some(&id)).await {
                    log::warn!("[Sion][board] ménage des cartes supprimées impossible : {error}");
                }
            });
        }
        self.events
            .send(Event::Boards {
                board,
                room,
                sounds,
                memes,
                can_upload,
            })
            .await?;
        Ok(())
    }

    /// Bytes of a media to save or copy: local file of the profile (`local:`,
    /// never outside it) or remote media (`media`).
    pub async fn media_bytes(&self, url: &str) -> Result<Vec<u8>> {
        if let Some(local) = url.strip_prefix("local:") {
            let path = PathBuf::from(local).canonicalize()?;
            anyhow::ensure!(
                path.starts_with(self.directory.canonicalize()?),
                t("gpui.ui.this_file_does_not_belong_to_this_profile")
            );
            return Ok(tokio::fs::read(path).await?);
        }
        self.media(url).await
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
        download_http(url, link_fixture_allows_private()).await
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
                            <= crate::video_loader::abi::MEME_MAX_BYTES,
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
        // Before `events.close()`: the actions dispatched afterwards will reach
        // nobody. The exact paths created by this instance are removed here,
        // and a late result will be refused by the closed registry.
        let imports_removed = self.close_import_temps();
        if imports_removed > 0 {
            log::info!(
                "[Sion][imports] {imports_removed} temporaire(s) supprimé(s) à la fermeture"
            );
        }
        self.cancel_chat_videos();
        self.draft_cancellations.lock_or_recover().clear();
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
            backend.voice.leave().await;
            backend.core.fermer().await;
        })
    }

    pub fn save_preferences(self: &Arc<Self>, preferences: &Preferences) {
        crate::tools::configure(preferences);
        let revision = {
            let mut pending = self.preferences.lock_or_recover();
            pending.0 += 1;
            pending.1 = preferences.clone();
            pending.0
        };
        let backend = self.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if backend.preferences.lock_or_recover().0 == revision {
                backend.flush_preferences().await;
            }
        });
    }

    async fn flush_preferences(&self) {
        let _write = self.preference_write.lock().await;
        let preferences = self.preferences.lock_or_recover().1.clone();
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

/// Merges the pages of a space hierarchy: the next pages add their rooms
/// without overwriting the root node of the first one, the only one with the
/// complete `children_state`.
pub(crate) fn fusionner_hierarchie(pages: Vec<Value>) -> Value {
    let mut rooms: Vec<Value> = Vec::new();
    let mut vus: Vec<String> = Vec::new();
    for page in pages {
        for room in page
            .get("rooms")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let Some(id) = room.get("room_id").and_then(Value::as_str) else {
                continue;
            };
            if vus.iter().any(|connu| connu == id) {
                continue;
            }
            vus.push(id.to_owned());
            rooms.push(room);
        }
    }
    json!({ "rooms": rooms })
}

impl Backend {
    /// Converts an `mxc://` address into an http media URL, for the thumbnails.
    pub fn media_url(&self, mxc: &str) -> Option<String> {
        self.core.url_media(mxc)
    }
}


/// A joined direct message, without a voice participant, where the user is the
/// only living member is "empty" and can be left. Shared by the real path
/// (`Backend::clean_dms`) and the preview (`open_clean_dms`): a single rule, so
/// that the harness tests the one that runs.
pub(crate) fn clean_dm_rule(
    is_dm: bool,
    is_space: bool,
    is_soundboard: bool,
    membership: &str,
    voice_users: usize,
    members: Option<&[sion_matrix::MembreSalon]>,
    me: &str,
) -> bool {
    is_dm
        && !is_space
        && !is_soundboard
        && membership == "join"
        && voice_users == 0
        && !me.is_empty()
        && members.is_some_and(|members| members.len() == 1 && members[0].user_id == me)
}
