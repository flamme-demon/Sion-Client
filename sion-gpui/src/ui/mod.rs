mod access;
mod account;
mod account_devices;
mod add_space;
mod admin_menu;
mod advanced_settings;
mod albums;
mod appearance;
mod audio_trim;
mod autocomplete;
mod backgrounds;
mod board_editor;
mod board_import;
mod board_library;
mod board_shortcuts;
mod boards;
mod camera_effects_ui;
mod camera_preview;
mod camera_strip;
mod chat;
mod chat_albums;
mod chat_video;
mod code_colors;
mod components;
mod composer_files;
mod connection_banner;
mod desktop;
mod dialogs;
mod directory;
mod downloads;
mod emoji;
mod error_banner;
mod frame_trace;
mod hover;
mod icons;
mod image_cropper;
mod image_viewer;
mod inline_player;
mod language;
mod layout_settings;
mod link_preview;
mod login;
mod matrix_html;
mod meeting;
mod member_menu;
mod message_menu;
mod models;
mod navigation;
mod onboarding;
mod panels;
mod pins;
mod poll;
mod popout;
#[cfg(debug_assertions)]
mod preview;
#[cfg(debug_assertions)]
mod showcase_preview;
mod reconnection_card;
mod rich_text;
mod room_settings;
mod scroll;
mod settings;
mod settings_parity;
mod settings_kit;
mod settings_window;
mod share_options;
#[cfg(debug_assertions)]
mod share_preview;
#[cfg(debug_assertions)]
mod camera_strip_preview;
mod shares;
mod space_entry;
mod spaces;
mod threads;
mod video_sites;
mod transcript_export;
mod transcript_summary;
mod transcripts;
mod unread;
mod update_banner;
mod incoming_links;
mod verification_banner;
mod voice_panel;

use settings_window::fold_search;
use components::{actions_menu, category_choices, dragged_rect, knock_tooltip, progress_label};
use crate::sync_ext::LockExt;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use emoji::EmojiTarget;
use gpui::{prelude::*, *};
use gpui_component::{
    Disableable, Icon, Selectable, Sizable, Theme, ThemeMode,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
    slider::{Slider, SliderEvent, SliderState},
    text::TextView,
};
use icons::IconName;
use serde_json::{Value, json};
use sion_matrix::{
    DetailsSalon, EtatConnexion, EtatVerification, FilSalon, LecturesSalon, Meme, Message, Salon,
    Son,
};

use crate::i18n::{args as t_args, t};
use crate::{
    backend::{Action, Backend, Event, Mutation, Query},
    config::Preferences,
};

actions!(
    sion,
    [
        CloseOverlay,
        ToggleSidebar,
        ShowSettings,
        FocusSearch,
        ToggleMute,
        ToggleDeafen,
        QuitApplication
    ]
);

mod theme;
use theme::{Palette, component_theme};

#[cfg(debug_assertions)]
actions!(
    sion,
    [
        PreviewHistory,
        PreviewBackgroundTraffic,
        PreviewAlbumAppend,
        PreviewAlbumEdit,
        PreviewAlbumRemove,
        PreviewAlbumJump
    ]
);

#[derive(Clone, Debug, PartialEq)]
enum Page {
    Profile,
    Appearance,
    ChatSettings,
    Audio,
    Camera,
    Models,
    Security,
    Devices,
    Ignored,
    Shortcuts,
    #[cfg(debug_assertions)]
    Notifications,
    About,
    Discover,
    People,
    Space,
    Admin,
}
impl Page {
    fn account_panel(&self) -> bool {
        matches!(
            self,
            Self::Profile | Self::Security | Self::Devices | Self::Ignored
        )
    }
    fn settings_panel(&self) -> bool {
        #[cfg(debug_assertions)]
        if matches!(self, Self::Notifications) {
            return true;
        }
        matches!(
            self,
            Self::Appearance
                | Self::ChatSettings
                | Self::Audio
                | Self::Shortcuts
                | Self::About
                | Self::Camera
                | Self::Models
        )
    }
}

#[derive(Clone, Debug)]
enum FormKind {
    DeleteAccount,
    CueUrl,
    CreateRoom,
    JoinRoom,
    DirectMessage,
    Password,
    Recover,
    InitializeEncryption,
    RemoveDevice,
    Poll,
    AdminCommand,
    AdminAccount(&'static str),
    EditSound,
    EditMeme,
    DeleteBoardEntry,
    Kick,
    VoiceKick,
    Ban,
    GenerateVoice,
    RecoveryKey,
    Conservation,
    LoginQr,
    LogoutConfirm,
    ImportSound,
    ImportMeme,
}

struct Field {
    key: &'static str,
    label: &'static str,
    input: components::FieldInput,
    required: bool,
    secret: bool,
}

enum OverlayKind {
    ChatVideo,
    MessagePreview(Option<Box<Message>>),
    Page(Page),
    Form(FormKind),
    Image {
        image: Arc<RenderImage>,
        // Read by the preview report only (debug).
        #[cfg_attr(not(debug_assertions), allow(dead_code))]
        name: String,
    },
    Player(Arc<crate::media::Player>),
}

impl OverlayKind {
    /// True when this surface covers the chat and must therefore cut its gestures.
    ///
    /// The Account panel is a column rendered **next to** the chat, not a dialog: the
    /// chat stays usable with the panel open (dropping a file, pasting a picture,
    /// context menu of the messages). Any other variant (`Form`, `Image`, `Player`,
    /// previews, Settings window, modal page) is a real dialog and blocks the chat.
    /// Exhaustive match on purpose: a new overlay variant must choose its side
    /// explicitly.
    fn blocks_chat(&self) -> bool {
        match self {
            Self::Page(page) => !page.account_panel(),
            Self::ChatVideo
            | Self::MessagePreview(_)
            | Self::Form(_)
            | Self::Image { .. }
            | Self::Player(_) => true,
        }
    }
}

struct Overlay {
    kind: OverlayKind,
    title: String,
    room: String,
    target: String,
    fields: Vec<Field>,
    flags: BTreeMap<&'static str, bool>,
    data: Value,
    request: Option<u64>,
    error: Option<String>,
    success: Option<String>,
}

impl Overlay {
    /// Single-line inputs of the form, by field.
    fn inputs(&self) -> HashMap<&'static str, Entity<InputState>> {
        self.fields.iter().map(|f| (f.key, f.input.line_state().clone())).collect()
    }
}

#[derive(Clone)]
enum UiAction {
    ChatVideo,
    VideoAnalyze,
    VideoAutoImport,
    VideoInstall,
    VideoDownload,
    /// Attach the excerpt chosen in the trimmer of the video of the chat.
    VideoAttach,
    VideoQuality(u32),
    VideoBrowser(crate::ytdlp::Browser),
    VideoBrowserAdvanced,
    /// Line of a profile in the choice of the browser (folder found).
    BrowserProfile(video_sites::BrowserFlow, crate::ytdlp::Browser, std::path::PathBuf),
    /// "Always use this profile for this site" box.
    BrowserAlways(video_sites::BrowserFlow),
    /// "Change": opens the choice of the browser again.
    BrowserChange(video_sites::BrowserFlow),
    /// Settings → Tools: "Always" and "Forget" of a site.
    VideoSiteAlways(crate::video_browser::Site),
    VideoSiteForget(crate::video_browser::Site),
    VideoAttachLocal,
    ImportUrlInstall,
    ImportUrlDownload,
    ImportUrlBrowser(crate::ytdlp::Browser),
    ImportUrlBrowserAdvanced,
    ImportUrlUpdateYtdlp,
    ImportUrlQuality(u32),
    ImportUrlBack,
    AdminSection(admin_menu::AdminSection),
    AdminAccountFilter(admin_menu::AccountFilter),
    /// Opens the administration room and closes the window.
    AdminOpenRoom(String),
    /// Opens or closes the registration token form.
    AdminTokenForm,
    AdminTokenSubmit,
    /// "Invite someone": card, duration, creation, copy, mail, another.
    AdminInvite,
    AdminInviteDuration(admin_menu::InviteDuration),
    AdminInviteCreate,
    AdminInviteCopy,
    AdminInviteMail,
    AdminInviteNew,
    /// Invitation requests of the members: read again, create the link, refuse.
    AdminAsksRefresh,
    AdminAskLink(String),
    AdminAskRefuse(String),
    AdminAskRefuseCancel,
    AdminAskRefuseConfirm,
    /// Window of a space, "No account yet?": link created by an admin (create,
    /// copy, mail, another), or request of a member (send, copy and send the
    /// link that came back, ask again).
    SpaceInviteCreate,
    SpaceInviteCopy,
    SpaceInviteMail,
    SpaceInviteAgain,
    SpaceAskSend,
    SpaceAskCopy,
    SpaceAskMail,
    SpaceAskAgain,
    /// Approval form: ticks or unticks a space.
    AdminApproveSpace(String),
    /// Unfolds or folds the list of the rooms of a ticked space.
    AdmissionUnfold(String),
    /// Ticks or unticks a room.
    AdmissionRoom(String),
    /// Ticks (`true`) or unticks the displayed rooms of a space.
    AdmissionAll(String, bool),
    AdminForm(FormKind, String),
    AdminRefresh,
    AdminRoomFilter(String),
    AdminRoomReview(Option<String>),
    AdminDeleteRoom(String),
    AdminManageSpace(String),
    AdminChoice(&'static str, bool),
    InlinePlay {
        room: String,
        event: String,
        attachment: String,
        url: String,
        name: String,
        /// Sound alone: played in the card of the message.
        audio: bool,
    },
    InlinePause,
    InlineClose,
    InlineFullscreen,
    InlineMute,
    InlineVolume(f32),
    InlineSeek(u64),
    ReviewModelDelete(&'static str, String),
    ConfirmModelDelete,
    CancelModelDelete,
    ToggleAdmin,
    SaveAccountName,
    ProfileBanner(bool),
    Noop,
    Room(String),
    ChannelRoom(String),
    Space(Option<String>),
    Sidebar,
    SidebarReveal,
    LayoutOption(&'static str, String),
    ThemeFile(bool),
    BackgroundPick(String),
    BackgroundOption(String, &'static str, String),
    Panel(&'static str),
    Page(Page),
    Form(FormKind, String),
    Close,
    Submit,
    RegenerateLoginQr,
    Login,
    /// Sign-in (`false`) or Sign-up (`true`) tab.
    LoginTab(bool),
    /// Gestures of the entry screens.
    Entry(login::EntryAction),
    RegisterNext,
    RegisterBack,
    /// Waiting screen: check the approval of the account again.
    PendingCheck,
    PendingLogout,
    Send,
    /// Manual resending of a failed message, with its original transaction.
    RetryPending(String),
    Reply(String),
    /// Opens the thread started by this message in place of the room.
    OpenThread(String),
    /// Open thread: back to the room.
    CloseThread,
    /// Threads button of the header: opens or closes the list of the threads.
    ThreadsMenu,
    /// Tab of the list of the threads: "all", "followed" or "unread".
    ThreadFilter(&'static str),
    /// Follow (`true`) or stop following a thread, by its root.
    FollowThread(String, bool),
    /// Banner shown after a kick from the voice: join the room again.
    KickReconnect,
    /// Banner shown after a kick from the voice: close it.
    KickDismiss,
    Edit(String),
    CancelReply,
    /// "Go to the bottom" arrow: sticks the view to the last message again,
    /// marks the room as read and turns the red dot off.
    ScrollChatToBottom,
    Jump(String),
    PreviewMessageClose,
    RefreshPins,
    React(String, String),
    Pin(String),
    Copy(String),
    Upload,
    RemoveAttachment(String),
    RetryAttachment(String),
    CompressAttachment(String),
    Emoji(String),
    Query(Query, String),
    Mutate(Mutation, String, Value),
    Check(&'static str),
    ToggleSetting(&'static str),
    Accent(u32),
    Font(f32),
    Logout,
    Avatar,
    /// Confirm the crop in progress (avatar, logo of a space or a room).
    CropConfirm,
    /// Close the cropping editor without sending anything.
    CropCancel,
    /// Save the picture of a room (room settings).
    RoomAvatar(String),
    DismissVerification,
    /// Close the global error banner without touching the other surfaces.
    DismissError,
    Mute,
    Deafen,
    LeaveVoice,
    /// Gives up the automatic voice resumption without leaving the room.
    CancelVoiceReprise,
    JoinVoice(String),
    Share,
    /// Opens the share options window: `false` before starting, `true` to edit
    /// during a share (⚙ or ⋯ menu).
    ShareOptions(bool),
    /// Fold / unfold "Advanced settings" in the options window.
    ShareOptionsAdvanced,
    /// Open a section of the Settings window.
    SettingsSection(settings_window::SettingsSection),
    /// Panel background whose detail the Settings window shows.
    BackgroundScope(&'static str),
    /// Open the list of the rooms of "Room at startup".
    DefaultChannelPicker,
    /// Close the options window (Cancel, outside click, Escape).
    ShareOptionsClose,
    /// "Start the share" or "Apply" following the opening mode.
    ShareOptionsConfirm,
    /// Screen chosen in the options window (Windows only).
    ShareMonitor(usize),
    Camera,
    CameraDevice(String),
    CameraActivate,
    CameraRetry,
    CameraModalClose,
    /// Opens/closes the effects panel in the preview (✦ button).
    CameraEffectsToggle,
    /// ✦ entry of a published local tile: same dialog, panel open.
    CameraEffectsOpen,
    CameraEffectTab(u8),
    /// Step of 2 on the strength of the blur (4–24), keyboard and buttons.
    CameraBlurStep(i8),
    CameraEffectsReset,
    Sound(String),
    Meme(String),
    BoardCategory(bool, String),
    BrowseBoard(bool),
    BoardTop(bool),
    BoardFavorite(bool, String),
    BoardVolume(bool, f32),
    BoardEnabled(bool),
    RecordShortcut(&'static str),
    /// Removes the key of a board toggle (`toggle-sound`, `toggle-meme`).
    ClearShortcut(&'static str),
    /// Shortcut of a sound (`false`) or a meme (`true`), board_shortcuts.rs.
    BoardShortcutOpen(bool, String),
    BoardShortcutClear(bool, String),
    BoardShortcutRetry,
    BoardShortcutSave,
    BoardShortcutCancel,
    Language(&'static str),
    SettingValue(&'static str, String),
    SettingNumber(&'static str, f32),
    SelectTheme(String),
    RemoveTheme(String),
    CopyTheme,
    CueSource(&'static str),
    CueReset(&'static str),
    CuePreview(&'static str),
    AudioTestSpeaker,
    MemberMenu(member_menu::MemberAction),
    BoardTab(bool),
    /// Inline Voice pane: a single variant so that the wiring stays one line in
    /// `act`.
    VoicePanel(voice_panel::Commande),
    Preview(String, String),
    Save(String, String),
    /// Copies the displayed picture to the system clipboard (media url).
    CopyImage(String),
    OpenChatImage(String, String),
    ImageNavigate(i32),
    ImageZoom,
    ImageReply,
    Device(String, String),
    ExportPreferences,
    ImportPreferences,
    PlayerPause,
    PlayerSeek(i64),
    /// Opens Settings → Audio on the transcription card (the model is chosen
    /// and downloaded there, never through a selector in the panel).
    OpenTranscriptionSettings,
    /// Tab of the Transcription module: `false` = Live, `true` = History.
    TranscriptTab(bool),
    /// Opens a history detail (`Some(id)`, empty id = older lines without a
    /// session) or goes back to the list (`None`).
    TranscriptView(Option<String>),
    /// Sends the history request again after a failure, with a new id.
    TranscriptRetry,
    /// "End": opens the confirmation, which freezes the target session.
    TranscriptEndAsk,
    /// Closes the confirmation without sending anything.
    TranscriptEndCancel,
    /// "End for everyone" confirmed: end of the session for all the
    /// participants, checked again at the click.
    TranscriptEndForAll,
    /// Updates of the client (update_banner.rs).
    UpdateCheck,
    UpdateInstall,
    UpdateLater,
    /// Dialog of the notes of the offered version.
    UpdateNotes,
    UpdateNotesClose,
    /// Cross of the bubble that announces a new version.
    UpdateBubbleClose,
    /// Forgets the invitation link that waits for the connection.
    PendingLinkForget,
    /// GitHub page of the release, in the browser.
    UpdateReleasePage,
    UpdateBeta(bool),
    /// Download centre (downloads.rs).
    DownloadsToggle,
    DownloadsClose,
    DownloadsFilter(downloads::DownloadFilter),
    DownloadsClear,
    DownloadsOpenFolder,
    DownloadsPickFolder,
    DownloadsResetFolder,
    DownloadOpen(u64),
    DownloadReveal(u64),
    DownloadCancel(u64),
    DownloadRetry(u64),
    DownloadRemove(u64),
    /// "Save as…": native dialog, then the line of the centre.
    SaveAs(String, String),
    /// Microphone intent of the Transcription module, checked again at the
    /// click.
    TranscriptMic(bool),
    /// "Join" of the ribbon of the chat: the target is checked again before the
    /// module opens and the microphone is armed.
    TranscriptBannerJoin {
        room: String,
        session: Option<String>,
    },
    /// Closes the ribbon locally until the next invitation/session.
    TranscriptBannerDismiss(String),
    /// Runs the summary again after a failure, on the target kept at the click.
    TranscriptSummaryRetry,
    /// Publishes again a local summary whose sending to the session room failed
    /// (the local result stays readable).
    TranscriptSummaryRepublish,
    /// Opens or closes the card of the summary tied to the session being looked
    /// at.
    TranscriptSummaryView(bool),
    /// Copies the real result; without a real result, the action does nothing.
    TranscriptSummaryCopy,
    /// Saves the displayed session as local Markdown, summary included.
    TranscriptExport,
    /// "Remove my participation": confirmation then queue of the user's own
    /// ids.
    TranscriptDeleteMine,
    /// "Delete the session" (starter, PL 100 only).
    TranscriptDeleteAll,
    /// Confirms the mode waiting for a confirmation.
    TranscriptDeleteConfirm,
    /// Closes the confirmation without deleting anything.
    TranscriptDeleteCancel,
    /// Resumes a stopped queue (403 or failed step), after reading again.
    TranscriptDeleteResume,
    /// Closes the card; during a generation, giving up cancels it.
    TranscriptSummaryClose,
    MovePanel(String, String),
    Native(&'static str, Value),
    LocalPreview(PathBuf),
    Summarize,
    CameraOption(&'static str, Value),
    PickCameraBackground,
    Push(bool),
    EmojiPicker(String),
    PickEmoji(String),
    EmojiGroup(i64),
    BoardEmoji,
    PollEmoji(usize),
    PollAnswerAdd,
    PollAnswerRemove(usize),
    PollDeadline(&'static str),
    PollDeadlineToggle,
    BoardCategoryValue(String),
    BoardTest,
    ClearBoardEmoji,
    EmojiTab(bool),
    EnableGifs,
    RetryGifs,
    PickGif(String),
    NotificationMode(String),
    ImportStage(&'static str),
    ImportMode(crate::imports::SourceMode),
    ImportListen,
    ImportPublish,
    /// Audio trimmer of the form that adds a sound.
    ImportTrimPlay,
    /// Zoom of the trimmer: 1 closer, −1 further, 0 the whole source.
    ImportTrimZoom(i8),
    /// Cursor of the trimmer, in tenths of a second (±1, ±10 with Shift).
    ImportTrimNudge(i32),
    ImportTrimSnap,
    ImportTrimLock,
    ImportTrimFixStart,
    ImportTrimFixEnd,
    ImportTrimTest,
    #[cfg(debug_assertions)]
    Popout(String),
    /// Share displayed alone, on a black background, with `None` to close.
    ShareFullscreen(String),
    /// Share in a small window always on top.
    Pip(String),
    /// System overlay of several shares (mosaic mode, or meeting).
    PipMany(Vec<String>),
    /// System overlay of several streams with an explicit focus: a single
    /// window, synchronised again when the selection changes.
    PipManyFocus {
        keys: Vec<String>,
        focus: Option<String>,
    },
    /// Show the meeting with cameras and shares in Sion (internal card),
    /// possibly enlarging a stream.
    MeetingShow(Option<String>),
    /// Move the meeting to the system PiP (same window afterwards).
    MeetingSystem,
    /// Come back from the system meeting to the internal card.
    MeetingInternal,
    /// Close the meeting and give the streams back to the chat.
    MeetingClose,
    /// From a panel: open the internal card, or close the meeting.
    MeetingToggleMode,
    /// Tick/untick a stream without ever emptying the selection.
    MeetingToggle(String),
    /// Keep only one stream, enlarged.
    MeetingOnly(String),
    /// Toggle "all the streams (follow the arrivals)".
    MeetingAll,
    /// Enlarge a stream, or `""` for the explicit grid.
    MeetingFocus(String),
    /// Open/close the stream selector.
    MeetingPick,
    /// Enlarge a camera in its dedicated surface.
    CameraEnlarge(String),
    /// Close the enlarged camera (cross, veil, Escape).
    CameraCloseEnlarged,
    /// Hide the picture of a share while keeping its sound.
    HideShare(String),
    /// Close the open space window.
    CloseSpaceDialog,
    /// Open the "Add a space" dialog.
    AddSpace,
    /// Switch between "Join" (`false`) and "Create" (`true`).
    AddSpaceTab(bool),
    /// Tick/untick a setting of the dialog (public, migrations).
    AddSpaceFlag(&'static str),
    /// Tick/untick a room to attach.
    AddSpaceRoom(String),
    /// Choose/replace the draft logo.
    AddSpaceLogo,
    /// Join or create the space of the active tab.
    AddSpaceSubmit,
    /// Join the rooms ticked in "Choose rooms".
    JoinSelected,
    /// Open the space window on the requested tab: (space, tab).
    SpaceDialog(String, String),
    /// "Invite someone without an account": Members tab, block at the top.
    SpaceNewcomer(String),
    /// Open "Choose rooms" for this space.
    SpaceBrowse(String),
    /// Tick/untick a setting for creating a room in a space.
    SpaceRoomFlag(&'static str),
    /// Leave with the rooms (`true`) or only the space (`false`).
    SpaceLeaveMode(bool),
    /// Unlimited retention in the tab.
    SpaceConservationUnlimited,
    /// Ban instead of kicking a member of the library.
    SpaceLibraryBan,
    /// Copy the invitation link of a space.
    CopyInvite(String),
    /// Previous / next share in single view.
    ShareStep(i32),
    /// Show the share panel floating in Sion.
    ShareFloat,
    /// Mute a given share.
    SetShareMute(String, bool),
    /// Set the volume of a given share.
    SetShareVolume(String, f32),
    /// Open the settings of a room on the requested tab: (room, tab).
    RoomDialog(String, String),
    /// Open the confirmation to leave the room (context menu).
    RoomLeavePrompt(String),
    /// Mark a room as read from its context menu.
    MarkRoomRead(String),
    /// Copy the link of a room and record it for the checker.
    RoomCopyLink(String),
    /// Chosen join rule: `public`, `restricted` or `invite`.
    RoomAccessChoice(&'static str),
    /// Chosen visibility of the history.
    RoomHistoryChoice(&'static str),
    /// Changed permission threshold: (key, level).
    RoomThreshold(&'static str, i64),
    /// Changed level of a member: (identifier, level).
    RoomMemberRole(String, i64),
    /// Unlimited retention in the Retention tab of the room.
    RoomConservationUnlimited,
    /// Show or close the confirmation to leave (Advanced tab).
    RoomLeaveConfirm(bool),
    /// Show or close the confirmation to enable the encryption.
    RoomEncryptionPrompt(bool),
    /// Confirm enabling the encryption (irreversible).
    RoomEncryptionConfirm,
    /// Remove the published address of the room (Access tab).
    RoomAliasRemove,
    /// Open the confirmation to clean the empty direct messages.
    CleanDms,
    /// Confirm the cleaning, or cancel it.
    CleanDmsConfirm,
    CleanDmsCancel,
}

/// Drag state for moving the enlarged picture.
struct ImagePanDrag {
    start_pos: Point<Pixels>,
    start_scroll: Point<Pixels>,
    moved: bool,
}

struct PendingMessage {
    room: String,
    transaction: String,
    text: String,
    /// Message that this one replies to: kept so that a resending after a cut
    /// has exactly the same target as the first sending.
    reply: Option<String>,
    edit: Option<String>,
    /// Root of the thread where the message goes (`m.thread`), known when
    /// sending: the open thread shows it there and the "Separate threads" mode
    /// removes it from the room. A resending keeps the same thread.
    thread: Option<String>,
    error: Option<String>,
    server_event: Option<String>,
    /// Time of the sending (ms): places and groups the bubble like a message.
    created: i64,
}

/// Fields of a resending, identical to the first sending: (room, text, reply,
/// edit, transaction). Pure, so it can be checked without a GPUI window.
fn retry_fields(
    pending: &PendingMessage,
) -> Option<(&str, &str, Option<&str>, Option<&str>, &str)> {
    pending.error.as_ref()?;
    Some((
        &pending.room,
        &pending.text,
        pending.reply.as_deref(),
        pending.edit.as_deref(),
        &pending.transaction,
    ))
}

/// Resends a failed message: same transaction (the engine is idempotent, a
/// possible duplicate is merged), so never a second line. Text of the kick
/// banner: "Kicked by Camille — reason".
fn kick_label(by: &str, reason: Option<&str>) -> String {
    let label = t_args("gpui.voiceKickedBy", &[("name", by.to_owned())]);
    match reason {
        Some(reason) => format!("{label} — {reason}"),
        None => label,
    }
}

fn retry_action(pending: &PendingMessage) -> Option<Action> {
    let (room, text, reply, edit, transaction) = retry_fields(pending)?;
    Some(Action::Send {
        room: room.to_owned(),
        text: text.to_owned(),
        reply: reply.map(str::to_owned),
        edit: edit.map(str::to_owned),
        thread: pending.thread.clone(),
        transaction: transaction.to_owned(),
    })
}

/// Size of one step of `charger_historique`. A shorter timeline does not fill
/// the view: there is nothing to scroll, so scrolling up will never ask for
/// more. A direct message that only knew its last poke would stay stuck on it,
/// the earlier ones never loaded.
const HISTORY_FILL: usize = 30;

/// Should the open room load its history without waiting for a scroll? Yes when
/// it has no timeline yet, or when it has less than one step of messages while
/// the server has others.
fn wants_history(timeline: Option<&FilSalon>) -> bool {
    timeline.is_none_or(|t| t.a_plus && t.messages.len() < HISTORY_FILL)
}

/// The oldest message of the timeline: reference of the automatic loading.
fn oldest_message(timeline: Option<&FilSalon>) -> Option<String> {
    timeline
        .and_then(|timeline| timeline.messages.first())
        .map(|message| message.event_id.clone())
}

/// Did the previous loading of this room add an older message? Also true when
/// nothing was asked for this room yet.
fn history_fill_progressed(
    last: Option<&(String, Option<String>)>,
    room: &str,
    oldest: &Option<String>,
) -> bool {
    last.is_none_or(|(filled, from)| filled != room || from != oldest)
}

/// Marks the message as failed without ever duplicating its line: `true` when a
/// sending in progress matched (otherwise the error stays global).
fn note_send_failed(
    pending: &mut [PendingMessage],
    room: &str,
    transaction: &str,
    message: &str,
) -> bool {
    let Some(pending) = pending
        .iter_mut()
        .find(|p| p.room == room && p.transaction == transaction)
    else {
        return false;
    };
    pending.error = Some(message.to_owned());
    true
}

/// Effect of an `Event::Connection` on the sign-in form: returns `(restoring,
/// restauration)`. A session being resumed keeps `restoring` true during
/// "Connexion" (`restauration` feeds the reconnection banner); the initial
/// `Deconnecte` of the watch, identical to that of an empty profile, does not
/// turn it off: `Event::RestoreFinished` decides.
pub(crate) fn restoring_connexion(
    restoring: bool,
    login_avant: bool,
    deconnecte_avant: bool,
    state: &EtatConnexion,
) -> (bool, bool) {
    let restauration = restoring && !(matches!(state, EtatConnexion::Connexion) && login_avant);
    let restoring = if matches!(state, EtatConnexion::Connexion) {
        restauration
    } else if matches!(state, EtatConnexion::Deconnecte) && deconnecte_avant {
        restoring
    } else {
        false
    };
    (restoring, restauration)
}

/// Did a session that becomes "Connecté" already exist? Yes when Sion resumes
/// it at startup or finds the network again; no right after a sign-in.
pub(crate) fn session_connue(reprise_avant: bool, session_avant: bool) -> bool {
    reprise_avant || session_avant
}

/// End of `Action::Restore`: without a resumed session (empty profile) the form
/// becomes active again. With a session, `restoring` stays with the `watch`:
/// its `Connexion`/`Connecte` may arrive before or after this event.
pub(crate) fn reprise_terminee(restoring: bool, resumed: bool) -> bool {
    restoring && resumed
}

pub struct SionApp {
    admin: admin_menu::AdminState,
    #[cfg(debug_assertions)]
    preview_render_count: u64,
    /// Preview: actions of board shortcuts that were run (harness).
    #[cfg(debug_assertions)]
    preview_board_shortcut_log: Vec<String>,
    #[cfg(debug_assertions)]
    preview_background_ticks: u64,
    #[cfg(debug_assertions)]
    preview_texture_reuses: u64,
    accent_picker: Entity<gpui_component::color_picker::ColorPickerState>,
    background_players: HashMap<String, Arc<crate::media::Player>>,
    /// Screen locked or off according to `screen_state`: the animated
    /// background stops there.
    screen_away: bool,
    /// Last state applied to the animated backgrounds, so as to log only the
    /// changes.
    backgrounds_playing: bool,
    background_frames: HashMap<String, Arc<RenderImage>>,
    background_requests: HashSet<String>,
    background_seen: HashSet<String>,
    resizing: Option<desktop::ResizeSession>,
    share_gesture: Option<shares::ShareGesture>,
    /// Meeting with cameras and shares: single state, catalogue and internal
    /// card.
    meeting: meeting::MeetingState,
    meeting_gesture: Option<meeting::MeetingGesture>,
    meeting_focus: FocusHandle,
    /// Streams suspended by the network budget: the pixels are gone, the stream
    /// stays in the catalogue and in the selection. Erased at the first
    /// received frame (resumption) or at the real removal.
    suspended_streams: HashSet<String>,
    /// Last `set_video_view` demand pushed to the engine: (room, focus, visible
    /// ones). Compared before sending, the demand is never computed and sent
    /// again at each frame.
    video_view_sent: RefCell<Option<(String, Option<String>, Option<Vec<String>>)>>,
    /// Number of real sendings, so that the harness proves that nothing is sent
    /// again per frame.
    #[cfg(debug_assertions)]
    video_view_pushes: std::cell::Cell<u32>,
    hovered_voice: Option<(String, Bounds<Pixels>)>,
    member_menu: Option<member_menu::MemberMenu>,
    /// Message menu, "list" then "confirmation of the deletion" phases anchored
    /// to the same point of the right click.
    message_menu: Option<message_menu::MessageMenu>,
    member_volume: Entity<SliderState>,
    audio_sliders: [Entity<SliderState>; 2],
    background_sliders: [Entity<SliderState>; 7],
    startup_room_applied: bool,
    hover_epoch: u64,
    /// End of the pulse around the waiting space invitations.
    invite_pulse_until: Option<std::time::Instant>,
    /// The first list of the session has already made the invitations pulse.
    invite_pulse_primed: bool,
    hover_closing: bool,
    hover_pointer: Point<Pixels>,
    recording_shortcut: Option<&'static str>,
    /// Capture window of the shortcut of a sound or a meme.
    board_shortcut_capture: Option<board_shortcuts::Capture>,
    /// Actions refused by the system (key taken elsewhere).
    refused_shortcuts: Vec<String>,
    /// Sound or meme whose deletion is requested: its shortcut goes when the
    /// board read again no longer contains it.
    board_delete_pending: Option<(Option<String>, String)>,
    account_subscription: Option<Subscription>,
    module_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    drop_target: Option<desktop::DropTarget>,
    /// Layout gesture, focus of the modules and dragging card.
    disposition: desktop::DispositionState,
    backend: Arc<Backend>,
    preferences: Preferences,
    palette: Palette,
    connection: EtatConnexion,
    rooms: Vec<Salon>,
    server_navigation: Option<sion_matrix::NavigationAdministration>,
    timelines: HashMap<String, FilSalon>,
    /// Share currently displayed in full screen, if any.
    fullscreen_share: Option<String>,
    /// Camera enlarged in its dedicated surface, closed by Escape.
    camera_expanded: Option<String>,
    /// Drag in progress to move the enlarged picture in the viewer.
    image_drag: Option<ImagePanDrag>,
    /// Context menu of a space: identifier and position of the right click.
    space_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    /// Context menu of a room: identifier ("@dm" for the direct messages tab)
    /// and position of the right click.
    room_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    /// "Room settings" window: target room and open tab.
    room_dialog: Option<room_settings::RoomDialog>,
    /// Empty direct messages offered for leaving (direct messages tab).
    clean_dms: Option<Vec<serde_json::Value>>,
    /// Request in flight for this list.
    clean_dms_request: Option<u64>,
    /// "Manage the space" window: target space and open tab.
    space_dialog: Option<spaces::SpaceDialog>,
    /// "Add a space" dialog (+ button of the rail).
    add_space: Option<add_space::AddSpaceDialog>,
    /// Directory and "Join" field of Discover and of the assistant.
    directory: Option<directory::Directory>,
    /// Screen share options window: opened before starting, or during a share
    /// through ⚙ / the ⋯ menu with "Apply".
    share_options: Option<share_options::ShareOptions>,
    /// Preview counters: "Start" and "Apply" really clicked.
    share_confirmed: u32,
    share_applied: u32,
    /// "Choose rooms" window, opened from the Rooms tab.
    space_browse: Option<String>,
    /// Rooms discovered for the selection window, and selection in progress.
    space_rooms: Option<(String, serde_json::Value)>,
    space_pending: bool,
    space_request: Option<(u64, String)>,
    space_selection: std::collections::HashSet<String>,
    /// Entries into a space in progress (common rooms joined at once).
    space_entries: Vec<space_entry::SpaceEntry>,
    /// Memberships to a space whose success starts this entry.
    space_entry_after: HashMap<u64, String>,
    /// Requests to join sent from "Choose rooms": request and room, for the
    /// "Sending…" label.
    space_knock_requests: HashMap<u64, String>,
    /// Grouped joining in progress: request and state of the button.
    space_join_request: Option<u64>,
    space_join_pending: bool,
    /// Errors per room returned by the engine, one line each.
    space_join_error: Option<String>,
    /// Rooms joined through this window, for "Already joined" before the
    /// synchronisation.
    space_joined_rooms: std::collections::HashSet<String>,
    /// Search field of the "Choose rooms" window.
    space_search: Entity<InputState>,
    /// Shares whose picture was hidden while keeping the sound.
    hidden_shares: std::collections::HashSet<String>,
    /// Share displayed when not in mosaic.
    share_index: usize,
    /// Open overlays (PiP), distinct from the detached windows: otherwise both
    /// buttons would fight for the same entry and the second click would just
    /// bring the first window back.
    pips: HashMap<String, gpui::WindowHandle<popout::VideoPopout>>,
    /// Stream focused by a double click in an overlay: the view demand carries
    /// it to the budget so that a suspended stream chosen in the PiP can be
    /// admitted again, without a render loop.
    pip_focus: Option<String>,
    /// Rectangle on screen of each share tile, recorded at render: it converts
    /// the position of the mouse into normalised coordinates.
    share_bounds:
        std::cell::RefCell<HashMap<String, Rc<std::cell::RefCell<Option<Bounds<Pixels>>>>>>,
    /// Last sending of the position: limited to ~20 per second, a share needs
    /// no more and the channel does not like bursts.
    cursor_sent: std::cell::Cell<Option<Instant>>,
    /// One scroll handle per surface, kept from one render to the next: a new
    /// handle at each frame would lose the offset and make the bar jump. In a
    /// `RefCell` so that the bar can be placed from a `&self` render.
    scrolls: std::cell::RefCell<HashMap<String, ScrollHandle>>,
    /// Timestamp of the start: without a persisted read marker, only what
    /// arrives afterwards counts, never the whole reloaded history.
    started_at: i64,
    details: HashMap<String, Arc<DetailsSalon>>,
    selecting_rooms: HashSet<String>,
    receipts: HashMap<String, LecturesSalon>,
    pins: HashMap<String, Arc<Vec<pins::PinRow>>>,
    pin_ui: pins::PinUi,
    transcripts: HashMap<String, Vec<sion_matrix::EvenementSion>>,
    /// Interface state of the Transcription module, reset when the voice room
    /// changes: tab, detail being looked at and end confirmation.
    transcript_tab_history: bool,
    transcript_viewed: Option<String>,
    transcript_ui_room: Option<String>,
    transcript_end_confirm: bool,
    transcript_end_room: Option<String>,
    update: update_banner::UpdateState,
    /// Invitation links received from the system (incoming_links.rs).
    incoming_links: incoming_links::IncomingLinks,
    /// Download centre (downloads.rs).
    downloads: downloads::Downloads,
    /// Session targeted by "End": an end or a change of session closes the
    /// confirmation, even when the voice room has not changed.
    transcript_end_session: Option<String>,
    /// Invitation (or active session) whose chat ribbon was closed locally; a
    /// new key brings it back.
    transcript_banner_dismissed: Option<String>,
    /// Availability of the ASR model, computed by the same resolver as the
    /// Settings/the worker and remembered by (preset, path).
    transcription_ready: std::cell::RefCell<Option<(String, bool)>>,
    transcript_history: transcripts::TranscriptHistory,
    /// Local summary: reserved id, target (account/room/session) and result
    /// tied to the session being looked at.
    transcript_summary: transcript_summary::TranscriptSummary,
    /// Visual feedback of the local Markdown export of the displayed session.
    transcript_export: transcript_export::TranscriptExport,
    /// Deletion of a session: power, facts read, persisted queue(s),
    /// confirmation and wait for the limit of the server.
    transcript_delete: transcripts::TranscriptDelete,
    /// Simulated power of the deletion fixtures (preview only).
    #[cfg(debug_assertions)]
    preview_delete_power: i64,
    /// Id whose next simulated redaction returns 429 once.
    #[cfg(debug_assertions)]
    preview_delete_rate: Option<String>,
    /// Session rooms with a tombstone (seen, or deleted by the user): never
    /// listed in the history again, even before the next `Event::Rooms`.
    transcript_supprimes: HashSet<String>,
    typing: HashMap<String, Vec<String>>,
    message_documents: HashMap<String, (String, Arc<markdown::mdast::Node>)>,
    /// Polls whose automatic closing is already scheduled.
    poll_deadlines: HashSet<String>,
    /// A drag and drop of files hovers the conversation area.
    drop_paths: bool,
    trust: Option<EtatVerification>,
    composer: Entity<TextareaState>,
    /// Threads module: list of the threads of the room, or open thread with its
    /// composer.
    thread_panel: threads::ThreadPanel,
    /// Floating list of mentions and emojis of the composer.
    autocomplete: autocomplete::Autocomplete,
    /// Subscription to the interception of the keys of this list.
    autocomplete_keys: Option<Subscription>,
    files: composer_files::ComposerFiles,
    search: Entity<InputState>,
    member_search: Entity<InputState>,
    member_request: Option<String>,
    members_fingerprint: u64,
    members_rows: Vec<panels::MemberRow>,
    members_list: ListState,
    /// Bounded handles of the four horizontal strips and the four vertical
    /// columns of members. A handle created again at each render would lose the
    /// offset, and one key per filter would leak entries.
    members_band: [ScrollHandle; 4],
    members_columns: [UniformListScrollHandle; 4],
    board_search: [Entity<InputState>; 2],
    board_lists: [ListState; 2],
    board_library: Option<board_library::Library>,
    board_layout_keys: [u64; 2],
    emoji_search: Entity<InputState>,
    gif_search: Entity<InputState>,
    /// Section displayed in the Settings window, kept for the session.
    settings_section: settings_window::SettingsSection,
    /// Panel background detailed under the thumbnails (Appearance).
    settings_background_scope: &'static str,
    /// Search of the navigation of the Settings.
    settings_search: Entity<InputState>,
    /// List of the rooms of "Room at startup", opened by the field.
    default_channel_open: bool,
    /// Search of this list, displayed beyond fifteen rooms.
    default_channel_search: Entity<InputState>,
    emoji_picker: Option<emoji::EmojiPicker>,
    link_previews: HashMap<String, Option<crate::links::Preview>>,
    server: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    registration_token: Entity<InputState>,
    login: login::LoginState,
    register: bool,
    restoring: bool,
    /// A session was saved at startup: while it is being resumed, the opening
    /// screen replaces the sign-in form.
    saved_session: bool,
    /// A Matrix session exists (connected, or resumed offline): the banner then
    /// replaces the toast for the synchronisation errors.
    session_ouverte: bool,
    /// Identity (user, device) kept when `Connecte` is no longer true: the
    /// workspace stays displayed during a network cut.
    compte: Option<(String, String)>,
    /// Account managed on the page of its server (OAuth): Sion has no password
    /// to change nor to ask for again.
    browser_account: bool,
    /// Password rules of the server of the session.
    password_policy: sion_matrix::PolitiqueMotDePasse,
    login_busy: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    form_subscriptions: Vec<Subscription>,
    /// Subscriptions of the fields of the "Room settings" window: typing must
    /// refresh the state of the Save button.
    room_subscriptions: Vec<Subscription>,
    list: ListState,
    chat_rows: Vec<std::ops::Range<usize>>,
    chat_video: Option<chat_video::VideoImport>,
    overlay: Option<Overlay>,
    requests: u64,
    reply: Option<String>,
    edit: Option<String>,
    pending: Vec<PendingMessage>,
    sounds: Vec<Son>,
    memes: Vec<Meme>,
    board: Option<String>,
    /// Room really read for the displayed board, and reload already scheduled:
    /// an addition or a deletion made elsewhere arrives through the
    /// synchronisation (timeline of the room), not through the Sion event of
    /// the local addition.
    board_room: Option<String>,
    board_reload_pending: bool,
    board_scope: Option<Option<String>>,
    emoji_images: HashMap<String, Option<Arc<RenderImage>>>,
    emoji_decode_count: u64,
    emoji_budget: crate::image_cache::ImageBudget,
    board_category: [String; 2],
    board_top: [bool; 2],
    images: HashMap<String, Arc<RenderImage>>,
    image_owner: WeakEntity<Self>,
    image_budget: crate::image_cache::ImageBudget,
    image_load_count: u64,
    image_requests: HashSet<String>,
    /// Photos whose message announces a size lying on its side. Kept when the
    /// picture leaves the memory, so that its line keeps its height.
    turned_images: HashSet<String>,
    /// Media that failed recently: requested again after the cooldown of the
    /// engine, or as soon as the network comes back.
    image_failed: crate::image_cache::Failures,
    /// Link previews that failed recently (short TTL).
    link_preview_failed: crate::image_cache::Failures,
    notice: Option<(String, Instant)>,
    /// Kicked out of the voice: (room, "Kicked by … — reason"), kept until
    /// "Reconnect", the cross or a return to the voice.
    voice_kick: Option<(String, String)>,
    /// Global error banner. Set it with `set_error`, which opens a new
    /// generation: the same message set again restarts its timer.
    error: Option<String>,
    error_generation: u64,
    /// Generation and message that the disappearance timer already follows.
    error_timer: Option<(u64, String)>,
    /// Mouse over the card: the disappearance is suspended while reading.
    error_hovered: bool,
    /// Preview: it only disappears when the harness sets a delay.
    #[cfg(debug_assertions)]
    error_dismiss_ms: Option<u64>,
    /// Notice whose end repaint (5 s) is already scheduled.
    notice_repaint: Option<Instant>,
    last_typing: Instant,
    opening_media: Option<u64>,
    player_gain: f32,
    /// Title of the player window: the name of the file, not that of the cache.
    player_title: Option<String>,
    player_image: Option<Arc<RenderImage>>,
    inline: Option<inline_player::InlinePlayer>,
    inline_drag: Option<inline_player::SeekDrag>,
    chat_width: f32,
    /// A message of someone else arrived while the view was scrolled up: the
    /// red dot of the "go to the bottom" arrow. Erased when going back to the
    /// bottom or clicking the arrow.
    chat_new_below: bool,
    previous_overlay: Option<Overlay>,
    image_viewer_scroll: ScrollHandle,
    image_gallery: Option<image_viewer::Gallery>,
    /// Picture copy in progress or confirmed: (request, url, confirmed). The
    /// confirmation expires after 1500 ms.
    image_copy: Option<(u64, String, bool)>,
    /// Picture cropping editor (avatar, logo of a space or a room).
    crop: Option<image_cropper::CropSession>,
    /// Zoom slider of the cropping editor.
    crop_zoom: Entity<SliderState>,
    preview_mode: bool,
    /// Harness: applies the admission guard of the engine to the synthetic
    /// frames, to prove that a suspended picture is refused.
    #[cfg(debug_assertions)]
    preview_engine_gate: bool,
    preview_label: bool,
    board_sliders: [Entity<SliderState>; 2],
    edit_gain: Entity<SliderState>,
    /// Audio trimmer of a new sound: region and cursor are the source of truth
    /// of the published bounds (the text fields are only a mirror).
    import_trim: Option<audio_trim::Trimmer>,
    /// Peak envelope of the current staged source and the key that describes
    /// it.
    import_trim_peaks: Option<(String, Arc<audio_trim::PeakEnvelope>)>,
    /// Key of the source whose envelope is being decoded.
    import_trim_source: Option<String>,
    /// Cancels the decoding of the peaks (armed when the source changes).
    import_trim_stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Decoding error of the waveform (the audio can still be published).
    import_trim_error: Option<String>,
    /// Strip of frames of a meme video (source, frames at regular intervals),
    /// above the overview of the trimmer.
    import_trim_frames: Option<(String, Vec<Arc<RenderImage>>)>,
    /// Screen of the meme trimmer: frame at the cursor at rest, current frame
    /// during the playback (same texture reused), last frame when stopped.
    import_video_image: Option<Arc<RenderImage>>,
    import_still_seq: u64,
    /// "Start" and "End" fields of the readout of the trimmer, and their
    /// subscriptions (Enter, leaving the field).
    import_trim_inputs: Option<(Entity<InputState>, Entity<InputState>)>,
    import_trim_input_subscriptions: Vec<Subscription>,
    /// Press in progress in the track: the loupe only opens when it lasts.
    import_trim_press: u64,
    /// Local listening in progress: range, clock and stop flag.
    import_audition: Option<board_import::ImportAudition>,
    import_audition_seq: u64,
    board_voice_tab: bool,
    board_can_upload: bool,
    /// Inline Voice form of the soundboard (no dialog).
    voice_panel: voice_panel::VoicePanel,
    shortcuts_active: bool,
    push_shortcut_held: bool,
    connected_at: i64,
    profile_name: Option<String>,
    profile_avatar: Option<String>,
    /// Avatar being prepared/uploaded (opacity + guard of the click).
    avatar_uploading: bool,
    /// Nom d'affichage en cours d'enregistrement.
    name_saving: bool,
    /// Banner being uploaded.
    banner_uploading: bool,
    /// Inline message of the Account panel: `(success, text)`.
    account_notice: Option<(bool, String)>,
    /// Password kept as long as the QR window is open, to create a new code.
    login_qr_password: Option<String>,
    /// Welcome assistant after a sign-up.
    onboarding: Option<onboarding::Onboarding>,
    /// Password of a sign-up in progress: it opens the assistant as soon as the
    /// session is connected, then is no longer kept.
    pending_onboarding: Option<onboarding::HeldPassword>,
    /// Devices present before the QR code: the probe looks for the new phone.
    login_qr_baseline: Option<Vec<String>>,
    /// Name of the phone detected by the probe ("“X” is connected").
    login_qr_connected: Option<String>,
    /// The verification banner is unfolded (incoming request).
    verification_expanded: bool,
    /// The user hid the banner for this request.
    verification_dismissed: bool,
    last_space: Option<String>,
    expanded_voice_rooms: HashSet<String>,
    history_loading: Option<String>,
    /// Room whose last history loading failed: no more automatic loading before
    /// coming back to it, otherwise a loop of errors.
    history_failed: Option<String>,
    /// Room and oldest message known at the last automatic loading. The next
    /// one is only requested when this one added an older message: otherwise a
    /// voice room made of thousands of call events and a few messages would be
    /// loaded back to its creation as soon as it opens. The messages received
    /// live start nothing again.
    history_fill_from: Option<(String, Option<String>)>,
    qr_request: Option<u64>,
    verification_qr: Option<Arc<RenderImage>>,
    login_qr: Option<Arc<RenderImage>>,
    voice: crate::voice::VoiceSnapshot,
    videos: HashMap<String, Arc<RenderImage>>,
    /// Private preview dialog: the only surface that shows the local capture.
    camera_modal: Option<camera_preview::CameraModal>,
    /// Converted picture of the last `PreviewFrame`, never in `videos`.
    camera_image: Option<Arc<RenderImage>>,
    camera_devices: Vec<crate::camera::CameraDevice>,
    camera_devices_loading: bool,
    /// A single logic for the effects of the preview and the Settings: growing
    /// version, applied configuration and edit in progress.
    camera_effects: crate::camera_effects_service::EffectsFlow,
    /// Effects processor: ready, or being prepared ("Preparing the effects…"
    /// message).
    camera_effects_ready: bool,
    camera_effects_status_error: Option<String>,
    /// Last failure to apply a setting (displayed rollback).
    camera_effects_apply_error: Option<String>,
    camera_background_requests: crate::camera_import::Requests,
    /// A single state probe at a time, stopped with the dialog.
    camera_effects_polling: bool,
    /// A single preview conversion task at a time.
    camera_pump_running: bool,
    /// Identity of the current dialog: a conversion started before a
    /// closing/reopening does not paint its frame in the new one.
    camera_modal_token: u64,
    /// Counters of the fixture (proof of a click, never read in production).
    #[cfg(debug_assertions)]
    preview_camera_counts: [u32; 3],
    popouts: HashMap<String, WindowHandle<popout::VideoPopout>>,
    audio_devices: Value,
    audio_settings_active: bool,
    audio_level: f32,
}

impl SionApp {
    pub fn new(
        backend: Arc<Backend>,
        receiver: async_channel::Receiver<Event>,
        preferences: Preferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::apply(&preferences.language);
        let server = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("sionchat.fr")
                .default_value(login::server_field_text(&preferences.server))
        });
        let username = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("entry.usernamePlaceholder")));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let registration_token =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("entry.tokenPlaceholder")));
        let login = login::LoginState::new(window, cx);
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.ui.search_channels")));
        let member_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("members.search")));
        let board_search = [
            cx.new(|cx| InputState::new(window, cx).placeholder(t("tts.source.searchSound"))),
            cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.searchMeme"))),
        ];
        let gif_search = cx.new(|cx| InputState::new(window, cx).placeholder(t("chat.searchGif")));
        let emoji_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("gpui.ui.search_emojis_e_g_smile_cat_heart"))
        });
        let default_channel_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.ui.search_channels")));
        let settings_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("gpui.settingsWindow.search"))
        });
        let accent_picker = cx.new(|cx| {
            gpui_component::color_picker::ColorPickerState::new(window, cx)
                .default_value(rgb(preferences.accent_custom.unwrap_or(preferences.accent)))
        });
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .placeholder(t("gpui.ui.write_a_message"))
                .default_value(
                    preferences
                        .active_room
                        .as_ref()
                        .and_then(|room| preferences.drafts.get(room))
                        .cloned()
                        .unwrap_or_default(),
                )
                .auto_grow(1, 5)
        });
        let board_sliders = [preferences.sound_volume, preferences.meme_volume].map(|volume| {
            cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(1.)
                    .step(0.05)
                    .default_value(volume)
            })
        });
        let background_scopes = [
            "chat",
            "channels",
            "members",
            "soundboard",
            "memeboard",
            "transcription",
            "pins",
        ];
        let background_sliders = std::array::from_fn(|i| {
            cx.new(|_| {
                SliderState::new()
                    .min(0.05)
                    .max(1.)
                    .step(0.05)
                    .default_value(
                        preferences
                            .layout
                            .backgrounds
                            .get(background_scopes[i])
                            .map(|b| b.opacity)
                            .unwrap_or(0.45),
                    )
            })
        });
        let audio_sliders = [
            cx.new(|_| {
                SliderState::new()
                    .min(0.001)
                    .max(0.1)
                    .step(0.001)
                    .default_value(preferences.mic_threshold)
            }),
            cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(1.)
                    .step(0.05)
                    .default_value(preferences.noise_mix)
            }),
        ];
        let edit_gain = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(3.)
                .step(0.05)
                .default_value(1.)
        });
        let member_volume = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(2.)
                .step(0.05)
                .default_value(1.)
        });
        let crop_zoom = cx.new(|_| {
            SliderState::new()
                .min(1.)
                .max(crate::image_crop::MAX_ZOOM)
                .step(0.01)
                .default_value(1.)
        });
        let mut subscriptions = vec![
            cx.subscribe(&member_volume, |this, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(value) = event else {
                    return;
                };
                if let Some(menu) = &this.member_menu {
                    this.preferences
                        .participant_volumes
                        .entry(menu.user.clone())
                        .or_default()
                        .volume = value.end();
                    this.apply_member_volumes();
                    cx.notify();
                }
            }),
            cx.subscribe(&crop_zoom, |this, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(value) = event else {
                    return;
                };
                if let Some(session) = this.crop.as_mut() {
                    session.set_zoom(value.end());
                    cx.notify();
                }
            }),
            cx.subscribe_in(&audio_sliders[0], window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event else {
                    return;
                };
                this.act(
                    UiAction::SettingNumber("mic-threshold", value.end()),
                    window,
                    cx,
                );
            }),
            cx.subscribe_in(&audio_sliders[1], window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event else {
                    return;
                };
                this.act(
                    UiAction::SettingNumber("noise-mix", value.end()),
                    window,
                    cx,
                );
            }),
            cx.subscribe_in(&edit_gain, window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event else {
                    return;
                };
                if let Some(field) = this
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == "gain"))
                {
                    field.input.set_value(value.end().to_string(), window, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&board_sliders[0], window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event else {
                    return;
                };
                this.act(UiAction::BoardVolume(false, value.end()), window, cx);
            }),
            cx.subscribe_in(&board_sliders[1], window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event else {
                    return;
                };
                this.act(UiAction::BoardVolume(true, value.end()), window, cx);
            }),
            cx.subscribe_in(&accent_picker, window, |this, _, event, window, cx| {
                if let gpui_component::color_picker::ColorPickerEvent::Change(Some(color)) = event {
                    let rgb = color.to_rgb();
                    let source = ((rgb.r * 255.).round() as u32) << 16
                        | ((rgb.g * 255.).round() as u32) << 8
                        | (rgb.b * 255.).round() as u32;
                    this.act(UiAction::Accent(source), window, cx);
                }
            }),
            cx.subscribe_in(
                &composer,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false,
                    } => this.act(UiAction::Send, window, cx),
                    InputEvent::Change => {
                        if let Some(room) = this.preferences.active_room.clone() {
                            let value = this.composer.read(cx).value().to_string();
                            // Open thread: its draft, the room keeps its own.
                            match this.open_thread_root().map(str::to_owned) {
                                Some(root) => {
                                    this.thread_panel.drafts.insert(root, value.clone());
                                }
                                None => {
                                    this.preferences.drafts.insert(room.clone(), value.clone());
                                    this.persist();
                                }
                            }
                            if this.last_typing.elapsed() > Duration::from_secs(4) {
                                this.backend.dispatch(Action::Typing {
                                    room,
                                    active: !value.is_empty(),
                                });
                                this.last_typing = Instant::now();
                            }
                        }
                        cx.notify();
                    }
                    _ => {}
                },
            ),
            cx.subscribe(&member_search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&board_search[0], |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&board_search[1], |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&emoji_search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&default_channel_search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&settings_search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&gif_search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.request_gifs(cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&password, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false, .. }) {
                    this.act(UiAction::Login, window, cx);
                }
                // Sign-up: the rules get ticked while typing.
                cx.notify();
            }),
            cx.observe(&login.code, |_, _, cx| cx.notify()),
            cx.subscribe_in(&login.email, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { secondary: false, .. } => this.act(UiAction::RegisterNext, window, cx),
                    InputEvent::Blur => this.login_email_left(),
                    _ => {}
                }
                cx.notify();
            }),
            cx.subscribe_in(&registration_token, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false, .. }) {
                    this.act(UiAction::RegisterNext, window, cx);
                } else if matches!(event, InputEvent::Change) {
                    this.login_token_changed(window, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&username, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { secondary: false, .. } => this.act(UiAction::Login, window, cx),
                    InputEvent::Blur => this.login_username_left(window, cx),
                    _ => {}
                }
                cx.notify();
            }),
            cx.subscribe(&server, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.observe_window_visibility(window, |this, _, window, _| {
                this.sync_background_playback(window);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                // Back to Sion: the waiting invitations make themselves known.
                if window.is_window_active() {
                    this.pulse_invitations(cx);
                }
                if !window.is_window_active() {
                    this.hover_epoch += 1;
                    this.hovered_voice = None;
                    this.hover_closing = false;
                }
                if !window.is_window_active() && !this.shortcuts_active {
                    this.act(UiAction::Push(false), window, cx);
                }
            }),
        ];
        // Windows does not tell a window that it hides it on another virtual
        // desktop: ask again every 2 s, and only when an animated background
        // exists.
        #[cfg(windows)]
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let alive = view.update_in(cx, |this, window, _| {
                    if !this.background_players.is_empty() {
                        this.sync_background_playback(window);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = receiver.recv().await {
                if view
                    .update_in(cx, |this, window, cx| {
                        this.receive(event, window, cx);
                        // An invitation link may be waiting for the session
                        // that this event has just made ready.
                        this.open_pending_link(window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let palette = Palette::new(&preferences);
        Theme::change(
            if preferences.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
        component_theme(&preferences, cx);
        let board_category = preferences.board_categories.clone();
        let board_top = preferences.board_top;
        for (i, key) in background_scopes.into_iter().enumerate() {
            subscriptions.push(cx.subscribe_in(
                &background_sliders[i],
                window,
                move |this, _, event, window, cx| {
                    let SliderEvent::Change(value) = event else {
                    return;
                };
                    this.act(
                        UiAction::BackgroundOption(key.into(), "opacity", value.end().to_string()),
                        window,
                        cx,
                    );
                },
            ));
        }
        let camera_effects =
            crate::camera_effects_service::EffectsFlow::new(preferences.camera_settings.clone());
        let mut app = Self {
            chat_video: None,
            admin: admin_menu::AdminState::default(),
            #[cfg(debug_assertions)]
            preview_render_count: 0,
            #[cfg(debug_assertions)]
            preview_board_shortcut_log: Vec::new(),
            #[cfg(debug_assertions)]
            preview_background_ticks: 0,
            #[cfg(debug_assertions)]
            preview_texture_reuses: 0,
            accent_picker,
            background_players: HashMap::new(),
            screen_away: false,
            backgrounds_playing: true,
            background_frames: HashMap::new(),
            background_requests: HashSet::new(),
            background_seen: HashSet::new(),
            resizing: None,
            share_gesture: None,
            meeting: meeting::MeetingState::default(),
            meeting_gesture: None,
            meeting_focus: cx.focus_handle(),
            suspended_streams: HashSet::new(),
            video_view_sent: RefCell::new(None),
            #[cfg(debug_assertions)]
            video_view_pushes: std::cell::Cell::new(0),
            hovered_voice: None,
            member_menu: None,
            message_menu: None,
            member_volume,
            audio_sliders,
            background_sliders,
            startup_room_applied: false,
            audio_settings_active: false,
            audio_level: 0.,
            hover_epoch: 0,
            invite_pulse_until: None,
            invite_pulse_primed: false,
            hover_closing: false,
            hover_pointer: point(px(0.), px(0.)),
            recording_shortcut: None,
            board_shortcut_capture: None,
            refused_shortcuts: Vec::new(),
            board_delete_pending: None,
            account_subscription: None,
            module_bounds: Rc::default(),
            drop_target: None,
            disposition: desktop::DispositionState::default(),
            backend: backend.clone(),
            preferences,
            palette,
            connection: EtatConnexion::Deconnecte,
            rooms: vec![],
            server_navigation: None,
            timelines: HashMap::new(),
            fullscreen_share: None,
            camera_expanded: None,
            image_drag: None,
            hidden_shares: Default::default(),
            share_index: 0,
            space_menu: None,
            room_menu: None,
            room_dialog: None,
            clean_dms: None,
            clean_dms_request: None,
            space_dialog: None,
            add_space: None,
            directory: None,
            share_options: None,
            share_confirmed: 0,
            share_applied: 0,
            space_browse: None,
            space_rooms: None,
            space_pending: false,
            space_request: None,
            space_selection: Default::default(),
            space_entries: Vec::new(),
            space_entry_after: HashMap::new(),
            space_knock_requests: HashMap::new(),
            space_join_request: None,
            space_join_pending: false,
            space_join_error: None,
            space_joined_rooms: Default::default(),
            space_search: {

                cx.new(|cx| {
                    InputState::new(window, cx).placeholder(t("spaces.searchRoomsPlaceholder"))
                })
            },
            pips: HashMap::new(),
            pip_focus: None,
            share_bounds: Default::default(),
            cursor_sent: std::cell::Cell::new(None),
            scrolls: Default::default(),
            started_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
            details: HashMap::new(),
            selecting_rooms: HashSet::new(),
            receipts: HashMap::new(),
            pins: HashMap::new(),
            pin_ui: Default::default(),
            transcripts: HashMap::new(),
            transcript_tab_history: false,
            transcript_viewed: None,
            transcript_ui_room: None,
            transcript_end_confirm: false,
            transcript_end_room: None,
            update: update_banner::UpdateState::detect(),
            incoming_links: incoming_links::IncomingLinks::load(
                &backend.directory,
                chrono::Utc::now().timestamp_millis(),
            ),
            downloads: downloads::Downloads::load(&backend.directory, true),
            transcript_end_session: None,
            transcript_banner_dismissed: None,
            transcription_ready: std::cell::RefCell::new(None),
            transcript_history: transcripts::TranscriptHistory::default(),
            transcript_summary: transcript_summary::TranscriptSummary::default(),
            transcript_export: transcript_export::TranscriptExport::default(),
            transcript_delete: transcripts::TranscriptDelete::default(),
            #[cfg(debug_assertions)]
            preview_delete_power: 100,
            #[cfg(debug_assertions)]
            preview_delete_rate: None,
            transcript_supprimes: HashSet::new(),
            typing: HashMap::new(),
            message_documents: HashMap::new(),
            poll_deadlines: HashSet::new(),
            drop_paths: false,
            trust: None,
            composer,
            thread_panel: threads::ThreadPanel::default(),
            autocomplete: Default::default(),
            autocomplete_keys: None,
            files: Default::default(),
            search,
            member_search,
            member_request: None,
            members_fingerprint: 0,
            members_rows: Vec::new(),
            members_list: ListState::new(0, ListAlignment::Top, px(400.)),
            members_band: std::array::from_fn(|_| ScrollHandle::default()),
            members_columns: std::array::from_fn(|_| UniformListScrollHandle::new()),
            board_search,
            board_lists: std::array::from_fn(|_| ListState::new(0, ListAlignment::Top, px(100.))),
            board_library: None,
            board_layout_keys: [0; 2],
            emoji_search,
            gif_search,
            settings_section: settings_window::SettingsSection::Appearance,
            settings_background_scope: "chat",
            settings_search,
            default_channel_open: false,
            default_channel_search,
            emoji_picker: None,
            link_previews: HashMap::new(),
            server,
            username,
            password,
            registration_token,
            login,
            register: false,
            restoring: true,
            saved_session: crate::tauri_import::session::session_present(
                &backend.directory.join("matrix"),
            ),
            session_ouverte: false,
            compte: None,
            browser_account: false,
            password_policy: Default::default(),
            login_busy: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
            form_subscriptions: Vec::new(),
            room_subscriptions: Vec::new(),
            list: ListState::new(0, ListAlignment::Bottom, px(600.)),
            chat_rows: vec![],
            overlay: None,
            requests: 0,
            reply: None,
            edit: None,
            pending: vec![],
            sounds: vec![],
            memes: vec![],
            board: None,
            board_room: None,
            board_reload_pending: false,
            board_scope: None,
            emoji_images: HashMap::new(),
            emoji_decode_count: 0,
            emoji_budget: crate::image_cache::ImageBudget::new(8 * 1024 * 1024),
            board_category,
            board_top,
            images: HashMap::new(),
            image_owner: cx.entity().downgrade(),
            image_budget: Default::default(),
            image_load_count: 0,
            image_requests: HashSet::new(),
            turned_images: HashSet::new(),
            image_failed: crate::image_cache::Failures::new(
                crate::image_cache::IMAGE_FAILURE_COOLDOWN,
            ),
            link_preview_failed: crate::image_cache::Failures::new(
                crate::image_cache::PREVIEW_FAILURE_COOLDOWN,
            ),
            notice: None,
            voice_kick: None,
            error: None,
            error_generation: 0,
            error_timer: None,
            error_hovered: false,
            #[cfg(debug_assertions)]
            error_dismiss_ms: None,
            notice_repaint: None,
            last_typing: Instant::now() - Duration::from_secs(10),
            opening_media: None,
            player_gain: 0.7,
            player_title: None,
            player_image: None,
            inline: None,
            inline_drag: None,
            chat_width: 0.,
            chat_new_below: false,
            previous_overlay: None,
            image_viewer_scroll: ScrollHandle::new(),
            image_gallery: None,
            image_copy: None,
            crop: None,
            crop_zoom,
            preview_mode: false,
            #[cfg(debug_assertions)]
            preview_engine_gate: false,
            preview_label: true,
            board_sliders,
            edit_gain,
            import_trim: None,
            import_trim_peaks: None,
            import_trim_source: None,
            import_trim_stop: None,
            import_trim_error: None,
            import_trim_frames: None,
            import_video_image: None,
            import_still_seq: 0,
            import_trim_inputs: None,
            import_trim_input_subscriptions: Vec::new(),
            import_trim_press: 0,
            import_audition: None,
            import_audition_seq: 0,
            board_voice_tab: false,
            board_can_upload: false,
            voice_panel: voice_panel::VoicePanel::new(window, cx),
            shortcuts_active: false,
            push_shortcut_held: false,
            connected_at: chrono::Utc::now().timestamp_millis(),
            profile_name: None,
            profile_avatar: None,
            avatar_uploading: false,
            name_saving: false,
            banner_uploading: false,
            account_notice: None,
            login_qr_password: None,
            onboarding: None,
            pending_onboarding: None,
            login_qr_baseline: None,
            login_qr_connected: None,
            verification_expanded: false,
            verification_dismissed: false,
            last_space: None,
            expanded_voice_rooms: HashSet::new(),
            history_loading: None,
            history_failed: None,
            history_fill_from: None,
            qr_request: None,
            verification_qr: None,
            login_qr: None,
            voice: Default::default(),
            videos: HashMap::new(),
            camera_modal: None,
            camera_image: None,
            camera_devices: Vec::new(),
            camera_devices_loading: false,
            camera_effects,
            camera_effects_ready: true,
            camera_effects_status_error: None,
            camera_effects_apply_error: None,
            camera_background_requests: Default::default(),
            camera_effects_polling: false,
            camera_pump_running: false,
            camera_modal_token: 0,
            #[cfg(debug_assertions)]
            preview_camera_counts: [0; 3],
            popouts: HashMap::new(),
            audio_devices: Value::Null,
        };
        app.focus.focus(window, cx);
        if let Some(message) = crate::tauri_import::take_pending_banner(&backend.directory) {
            app.notice = Some((message, Instant::now()));
        }
        backend.dispatch(Action::Restore);
        app.refresh_language(window, cx);
        Self::start_update_checks(cx);
        Self::watch_idle_images(window, cx);
        app
    }

    fn receive(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if self.receive_update(&event, cx) {
            return;
        }
        // Animated background: only its picture changes. Neither the rest of
        // the state nor the listeners are concerned, so nothing to draw again.
        if let Event::PlayerTick(id) = event
            && self.background_tick(id, window) {
                return;
            }
        if let Event::Activate { link } = event {
            self.receive_activate(link, window, cx);
            return;
        }
        if self.login_event(&event, window, cx) {
            return;
        }
        // Voice pane: its requests (catalogue, generation, publication) are
        // routed before any overlay logic. A generation opens no overlay;
        // without this routing its answer would fall into `Completed`.
        match &event {
            Event::Completed { id, data } => {
                if self.voice_panel_complete(*id, data, window, cx) {
                    return;
                }
            }
            Event::Failed {
                id: Some(id),
                message,
            } => {
                if self.voice_panel_failed(*id, message) {
                    cx.notify();
                    return;
                }
            }
            Event::Progress { id, percent, .. } => {
                if self.voice_panel_progress(*id, *percent) {
                    cx.notify();
                    return;
                }
            }
            _ => {}
        }
        // Local summary: its answers are matched by the id reserved at the
        // click. Intercepted here, before any generic routing, they can neither
        // write to `self.error` nor fill the current overlay.
        if self.transcript_summary_event(&event, cx) {
            cx.notify();
            return;
        }
        // Picture copy: answer matched by request, consumed before the preview
        // filter (the fixture mode must see the confirmation).
        if self.image_copied_event(&event, cx) {
            cx.notify();
            return;
        }
        // Welcome assistant: recovery key and displayed name.
        if self.onboarding_event(&event, cx) {
            return;
        }
        // Alias of an invitation link resolved by the server.
        if self.link_target_event(&event, window, cx) {
            return;
        }
        // Directory and "Join" field (Discover, welcome assistant).
        if self.directory_event(&event, cx) {
            return;
        }
        // Entry into a space: common rooms joined at once.
        if self.space_entry_event(&event, cx) {
            return;
        }
        // Answer of the space hierarchy requested by "Choose rooms".
        if let (Some((attendu, espace)), Event::Completed { id, data }) =
            (self.space_request.clone(), &event)
            && *id == attendu {
                self.space_request = None;
                self.space_pending = false;
                self.space_rooms = Some((espace, data.clone()));
                cx.notify();
                return;
            }
        // Grouped joining of "Choose rooms": the engine joined the rooms one by
        // one and returns the failures with their message. The failures stay
        // selected, the list is read again for "Already joined".
        if let Some(request) = self.space_join_request {
            match &event {
                Event::Completed { id, data } if *id == request => {
                    self.space_join_request = None;
                    self.space_join_pending = false;
                    let joined = data
                        .get("joined")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>();
                    self.space_joined_rooms.extend(joined);
                    let failures = data
                        .get("failures")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|echec| {
                            let room = echec.get("room").and_then(Value::as_str)?;
                            let nom = echec
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or(room);
                            let message = echec
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            Some((room.to_owned(), nom.to_owned(), message.to_owned()))
                        })
                        .collect::<Vec<_>>();
                    if failures.is_empty() {
                        self.space_browse = None;
                        self.space_rooms = None;
                        self.space_selection.clear();
                        self.space_join_error = None;
                    } else {
                        self.space_selection =
                            failures.iter().map(|(room, _, _)| room.clone()).collect();
                        self.space_join_error = Some(
                            failures
                                .iter()
                                .map(|(_, nom, message)| format!("{nom} : {message}"))
                                .collect::<Vec<_>>()
                                .join("\n"),
                        );
                        // Reads the hierarchy again: the joined rooms take
                        // their badge, the failures stay offered.
                        self.space_rooms = None;
                    }
                    cx.notify();
                    return;
                }
                Event::Failed {
                    id: Some(id),
                    message,
                } if *id == request => {
                    self.space_join_request = None;
                    self.space_join_pending = false;
                    self.space_join_error = Some(message.clone());
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        if self.admin_event(&event) {
            self.asks_sync_ready(window);
            cx.notify();
            return;
        }
        // Answer expected by the "Manage the space" window.
        if self.space_event(&event) {
            cx.notify();
            return;
        }
        // Answer expected by "Add a space" (options or mutation).
        if self.add_space_event(&event, window, cx) {
            cx.notify();
            return;
        }
        // Answer expected by the settings of a room, or by the cleaning of the
        // empty direct messages.
        if self.room_event(&event, window, cx) {
            cx.notify();
            return;
        }
        let admin_form_response = self.admin.open
            && match &event {
                Event::Completed { id, .. } | Event::Failed { id: Some(id), .. } => {
                    self.overlay.as_ref().is_some_and(|o| {
                        o.request == Some(*id)
                            && matches!(
                                o.kind,
                                OverlayKind::Form(
                                    FormKind::AdminAccount(_)
                                        | FormKind::CreateRoom
                                        | FormKind::AdminCommand
                                )
                            )
                    })
                }
                _ => false,
            };
        if admin_form_response && matches!(&event, Event::Completed { .. }) {
            // Approved account: the invitation it used is no longer offered
            // (that of the offered space, when it was ticked).
            if let Some((user, space)) = self
                .overlay
                .as_ref()
                .filter(|o| {
                    matches!(o.kind, OverlayKind::Form(FormKind::AdminAccount("approve")))
                })
                .map(|o| (o.target.clone(), self.admission_consumed_invite(&o.room)))
            {
                self.admin_account_admitted(&user);
                if let Some(space) = space {
                    self.invite_admitted(&space, &user);
                }
            }
            self.admin_refresh();
        }
        // Fixtures never open a Matrix session. Only local appearance/media
        // events are accepted so background decoding can be exercised too.
        // Import fixtures also feed their local, request-matched responses
        // through the production form handler, without opening a session.
        let local_import_response = match &event {
            Event::Completed { id, data }
                if data.get("import").is_some()
                    || data.get("import_preview").is_some()
                    || data.get("import_cancelled").is_some()
                    || data.get("import_published").is_some() =>
            {
                Some(*id)
            }
            Event::Failed { id: Some(id), .. } => Some(*id),
            _ => None,
        }
        .is_some_and(|id| {
            self.overlay.as_ref().is_some_and(|overlay| {
                overlay.request == Some(id)
                    && matches!(
                        overlay.kind,
                        OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
                    )
            })
        });
        // Reference excerpt of the Voice pane: its answers come before the
        // filter of the local players and before the generic routing, a late
        // `PlayerFailed` of a player already stopped included.
        if self.voice_panel_reference_event(&event, cx) {
            cx.notify();
            return;
        }
        let local_player_response = match &event {
            Event::OpenFile { request, .. } => {
                self.inline
                    .as_ref()
                    .is_some_and(|p| p.request == Some(*request))
                    || (self.image_gallery.is_some() && self.opening_media == Some(*request))
            }
            // Player window on a local file: only a player already open (or its
            // failure) comes back, never a network answer.
            Event::PlayerOpened { request, .. } | Event::MediaFailed { request, .. } => {
                self.inline
                    .as_ref()
                    .is_some_and(|p| p.request == Some(*request))
                    || self.opening_media == Some(*request)
            }
            Event::PreviewImage { request, .. } => {
                self.image_gallery.is_some() && self.opening_media == Some(*request)
            }
            Event::InlinePreview { session, .. } => {
                self.inline.as_ref().is_some_and(|p| p.id == *session)
            }
            Event::PlayerFailed { id, .. } => self
                .inline
                .as_ref()
                .and_then(|p| p.player.as_ref())
                .is_some_and(|p| p.id == *id),
            _ => false,
        };
        let login_refusal = self.login.entering() && matches!(event, Event::Failed { id: None, .. });
        if self.preview_mode
            && !login_refusal
            && !self.admin_fixture_navigation()
            && !admin_form_response
            && !local_player_response
            && !local_import_response
            && !self.local_advanced_response(&event)
            && !matches!(
                &event,
                Event::BackgroundLoaded { .. }
                    | Event::Timeline(_)
                    | Event::Image { .. }
                    | Event::LinkPreview { .. }
                    | Event::PanelBackgroundPicked { .. }
                    | Event::ThemeImported(_)
                    | Event::PlayerTick(_)
                    | Event::MessageRead { .. }
                    | Event::Pins { .. }
                    | Event::PinsFailed { .. }
                    | Event::AttachmentsSelected { .. }
                    | Event::ChatVideo { .. }
                    | Event::ChatVideoProgress { .. }
                    | Event::CameraBackground { .. }
                    | Event::BoardUrl { .. }
                    | Event::BoardUrlProgress { .. }
                    | Event::AttachmentPrepared { .. }
                    | Event::AttachmentProgress { .. }
                    | Event::AttachmentSent { .. }
                    | Event::DraftFinished { .. }
                    | Event::TranscriptHistory { .. }
                    // Synthetic Sion event of the Transcription harness: same
                    // routing as the Matrix stream (segments, sessions).
                    | Event::Sion(_)
            )
        {
            if let Event::PlayerOpened { player, .. } = &event {
                player.stop();
            }
            return;
        }
        match event {
            Event::TauriImported {
                preferences,
                report,
            } => {
                self.preferences = *preferences;
                self.board_category = self.preferences.board_categories.clone();
                self.board_top = self.preferences.board_top;
                self.palette = Palette::new(&self.preferences);
                crate::i18n::apply(&self.preferences.language);
                self.collect_backgrounds(window);
                self.persist();
                self.notice = Some((report.banner_message(), Instant::now()));
            }
            // Handled by `admin_event` before this filter (icon chosen in the
            // room creation form).
            Event::AdminRoomAvatar { .. } => {}
            Event::ChatVideo { id, result } => self.chat_video_result(id, result, window, cx),
            // Handled by receive_update and receive_activate before this match.
            Event::UpdateChecked { .. }
            | Event::UpdateProgress { .. }
            | Event::UpdateInstalled(_)
            | Event::Activate { .. } => {}
            // Routed by `login_event` at the top of `receive`.
            Event::ServerProbe { .. }
            | Event::UsernameChecked { .. }
            | Event::RegistrationToken { .. }
            | Event::EntryProgress(_)
            | Event::NewAccount(_)
            | Event::Suspended(_) => {}
            Event::PasswordPolicy(policy) => self.password_policy = policy,
            Event::ChatVideoProgress { id, phase, percent } => self.chat_video_progress(id, phase, percent),
            Event::BoardUrl { id, result } => self.board_url_result(id, result, window, cx),
            Event::BoardUrlProgress { id, phase, percent } => self.board_url_progress(id, phase, percent),
            Event::AttachmentsSelected {request,room,paths} => self.attachment_selection(request,room,paths),
            Event::AttachmentPrepared {room,id,result,oversize} => self.attachment_prepared(room,id,result,oversize,window),
            Event::AttachmentProgress {id,percent} => self.attachment_progress(id,percent),
            Event::AttachmentSent {request,room,id,caption} => self.attachment_sent(request,room,id,caption,window,cx),
            Event::DraftFinished {request,room,result} => self.draft_finished(request,room,result,window,cx),
            Event::PlayerFailed {id,message} => {
                if let Some(p) = self.inline.as_mut().filter(|p|p.player.as_ref().is_some_and(|p|p.id==id)) {
                    if let Some(player) = p.player.take() {player.stop();}
                    p.error = Some(message);
                } else if self.overlay.as_ref().is_some_and(|o|matches!(&o.kind,OverlayKind::Player(p) if p.id==id)) {
                    self.stop_player(window);
                    self.overlay = self.previous_overlay.take();
                    self.set_error(message);
                } else if let Some(player) = self.background_players.values().find(|p|p.id==id) {
                    player.stop();
                    self.set_error(message);
                }
            },
            Event::InlinePreview {session,request,position,image} => self.inline_preview(session,request,position,image,window),
            Event::ServerNavigation(navigation) => {
                if navigation.as_ref().is_none_or(|n|matches!(self.compte(), Some((utilisateur,appareil)) if utilisateur == n.utilisateur.as_str() && appareil == n.appareil.as_str())) {
                    let was_admin = self.server_admin();
                    self.server_navigation = navigation;
                    if !self.server_admin() { self.reset_admin(); }
                    if self.server_admin() && !was_admin {
                        self.watch_admissions(window, cx);
                    }
                    if !self.server_admin() && self.overlay.as_ref().is_some_and(|o|matches!(o.kind,OverlayKind::Page(Page::Admin)|OverlayKind::Form(FormKind::AdminAccount(_)|FormKind::AdminCommand))) {
                        self.overlay = None;
                        self.previous_overlay = None;
                    }
                }
            }
            Event::AccountBanner { banner, error } => {
                self.banner_uploading = false;
                if let Some(error) = error {
                    self.account_notice = Some((false, t("account.bannerError").to_owned()));
                    self.set_error(error);
                } else {
                    // The preview of the assistant shows the banner that was
                    // set.
                    if let Some(onboarding) = &mut self.onboarding {
                        onboarding.banner = banner.clone();
                    }
                    if let Some(overlay) = &mut self.overlay
                        && matches!(overlay.kind, OverlayKind::Page(Page::Profile)) {
                            overlay.data["banner"] = json!(banner);
                        }
                }
            }
            Event::AvatarPicked { target, bytes } => {
                let account = matches!(target, crate::image_crop::Target::Account);
                let banner = matches!(target, crate::image_crop::Target::Banner);
                if account {
                    self.avatar_uploading = false;
                }
                if banner {
                    self.banner_uploading = false;
                }
                if let Err(message) = self.open_crop_bytes(target, &bytes, window, cx) {
                    // The chosen file is not a readable picture: the surface
                    // that opened it carries the message.
                    if account {
                        self.account_notice =
                            Some((false, t("settings.errorProfile").to_owned()));
                    }
                    if banner {
                        self.account_notice = Some((false, t("account.bannerError").to_owned()));
                    }
                    self.set_error(message);
                }
                cx.notify();
            }
            Event::BannerPickClosed { error } => {
                self.banner_uploading = false;
                if let Some(error) = error {
                    self.account_notice = Some((false, t("account.bannerError").to_owned()));
                    self.set_error(error);
                }
                cx.notify();
            }
            Event::AvatarChanged { selected, result } => {
                self.avatar_uploading = false;
                if !selected {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.account_notice =
                            Some((true, t("settings.profileSaved").to_owned()));
                    }
                    Err(message) => {
                        self.account_notice =
                            Some((false, t("settings.errorProfile").to_owned()));
                        self.set_error(message);
                    }
                }
            }
            Event::PhoneConnected { name } => {
                if self
                    .overlay
                    .as_ref()
                    .is_some_and(|overlay| matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr)))
                {
                    self.login_qr_connected = Some(name);
                    cx.notify();
                }
            }
            Event::HistoryLoaded { room, error } => {
                if self.history_loading.as_ref() == Some(&room) {
                    self.history_loading = None;
                    if let Some(error) = error {
                        self.history_failed = Some(room);
                        self.set_error(error);
                    } else {
                        self.fill_history(&room);
                    }
                }
            }
            Event::Profile { user, name, avatar } => {
                if user == self.user_id() {
                    self.profile_name = Some(name);
                    self.profile_avatar = avatar;
                } else {
                    // The profile of another account has arrived: the Voice
                    // drafts of the old account must not follow.
                    let fermeture = self.voice_panel_reinitialiser(window, cx);
                    self.voice_panel_fermeture(fermeture);
                }
            }
            Event::ThemeImported(value) => {
                self.preferences.dark = value["mode"] == "dark";
                self.preferences.theme_id =
                    value["id"].as_str().unwrap_or("custom-theme").to_owned();
                self.preferences.theme_tokens = value["tokens"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(key, value)| {
                        value
                            .as_str()
                            .filter(|_| {
                                key.starts_with("color-") || key.starts_with("font-family-")
                            })
                            .map(|value| (key.clone(), value.to_owned()))
                    })
                    .collect();
                if !self.preferences.theme_id.starts_with("custom-") {
                    self.preferences.theme_id = format!("custom-{}", uuid::Uuid::new_v4());
                }
                let custom = crate::config::CustomTheme {
                    id: self.preferences.theme_id.clone(),
                    name: value["name"]
                        .as_str()
                        .unwrap_or("Imported theme")
                        .to_owned(),
                    author: value["author"].as_str().map(str::to_owned),
                    mode: if self.preferences.dark {
                        "dark"
                    } else {
                        "light"
                    }
                    .into(),
                    tokens: self.preferences.theme_tokens.clone(),
                };
                self.preferences.custom_themes.retain(|t| t.id != custom.id);
                self.preferences.custom_themes.push(custom);
                Theme::change(
                    if self.preferences.dark {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    Some(window),
                    cx,
                );
                self.palette = Palette::new(&self.preferences);
                component_theme(&self.preferences, cx);
                self.persist();
            }
            Event::PanelBackgroundPicked { scope, path } => {
                let config = self
                    .preferences
                    .layout
                    .backgrounds
                    .entry(scope)
                    .or_default();
                config.path = path;
                self.persist();
            }
            Event::ScreenAway(away) => {
                self.screen_away = away;
                self.sync_background_playback(window);
            }
            Event::BackgroundLoaded { key, image, player } => {
                let current = self.preferences.layout.backgrounds.values().any(|config| {
                    crate::backgrounds::key(&config.path, config.mode == "blur") == key
                });
                if current {
                    if let Some(image) = image
                        && let Some(old) = self.background_frames.insert(key.clone(), image) {
                            let _ = window.drop_image(old);
                        }
                    if let Some(player) = player {
                        // A visible window keeps animating even when another app
                        // has keyboard focus. Visibility is independent of focus.
                        player.set_paused(!self.backgrounds_should_play(window));
                        self.background_players.insert(key, player);
                    }
                } else if let Some(player) = player {
                    player.stop();
                }
            }
            Event::Qr {
                id,
                user,
                image,
                expires_at,
                baseline,
            } => {
                if user != self.user_id() {
                    return;
                }
                if let Some(expires_at) = expires_at {
                    let opened = self.overlay.as_ref().is_some_and(|overlay| {
                        overlay.request == Some(id)
                            && matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr))
                    });
                    if opened {
                        if let Some(overlay) = &mut self.overlay {
                            overlay.request = None;
                            overlay.fields.clear();
                            overlay.error = None;
                            overlay.data = json!({
                                "qr": true,
                                "expires_at": expires_at,
                                "issued_at": chrono::Utc::now().timestamp_millis(),
                            });
                        }
                        self.login_qr = Some(image);
                        self.login_qr_baseline = Some(baseline);
                        self.login_qr_connected = None;
                        // Countdown to the second and probe of the devices
                        // every 3 s: the first unknown device is the phone that
                        // has just scanned.
                        let baseline = self.login_qr_baseline.clone().unwrap_or_default();
                        cx.spawn_in(window, async move |view, cx| {
                            let mut ticks = 0u64;
                            loop {
                                cx.background_executor()
                                    .timer(Duration::from_secs(1))
                                    .await;
                                ticks += 1;
                                let active = view
                                    .update_in(cx, |this, _window, cx| {
                                        let active = this.login_qr.is_some()
                                            && this.login_qr_connected.is_none()
                                            && this.overlay.as_ref().is_some_and(|overlay| {
                                                matches!(
                                                    overlay.kind,
                                                    OverlayKind::Form(FormKind::LoginQr)
                                                ) && overlay.data["expires_at"].as_i64()
                                                    == Some(expires_at)
                                            });
                                        cx.notify();
                                        active
                                    })
                                    .unwrap_or(false);
                                if !active {
                                    break;
                                }
                                if ticks.is_multiple_of(3) {
                                    view.update_in(cx, |this, _window, _cx| {
                                        this.backend.dispatch(Action::ProbePhone {
                                            baseline: baseline.clone(),
                                        });
                                    })
                                    .ok();
                                }
                            }
                        })
                        .detach();
                    }
                } else if self.qr_request == Some(id) {
                    self.verification_qr = Some(image);
                }
            }
            #[cfg(target_os = "linux")]
            Event::Notification { target, reply } => {
                // A notification may outlive logout and a change of account.
                if self.user_id() != target.user {
                    return;
                }
                if let Some(text) = reply.filter(|text| !text.trim().is_empty()) {
                    self.backend.dispatch(Action::Send {
                        room: target.room,
                        text,
                        reply: Some(target.event),
                        edit: None,
                        thread: None,
                        transaction: uuid::Uuid::new_v4().to_string(),
                    });
                } else if self.invited_space(&target.room) {
                    window.activate_window();
                    self.open_space_dialog(target.room, spaces::SpaceTab::General, window, cx);
                } else {
                    window.activate_window();
                    self.select_room(target.room, window, cx);
                    self.act(UiAction::Jump(target.event), window, cx);
                }
            }
            Event::RestoreFinished { resumed } => {
                // Empty profile: `reprendre()` answered without a session, and
                // the `Deconnecte` of the watch cannot be told from that of the
                // startup. Without this event, `restoring` would stay true and
                // the button would show "Signing in…" forever.
                self.restoring = reprise_terminee(self.restoring, resumed);
                if !resumed {
                    self.saved_session = false;
                }
                self.open_deferred_invitation(window, cx);
            }
            Event::Connection(state) => {
                // A session being resumed keeps `restoring` true during
                // "Connexion": it shows the reconnection banner. The initial
                // Deconnecte of the watch (before the call to
                // `Action::Restore`) must not turn it off:
                // `Event::RestoreFinished` gives the form back.
                let login_avant = self.login_busy;
                let deconnecte_avant = matches!(self.connection, EtatConnexion::Deconnecte);
                let reprise_avant = self.restoring;
                let session_avant = self.session_ouverte;
                let (restoring, restauration) = restoring_connexion(
                    self.restoring,
                    login_avant,
                    deconnecte_avant,
                    &state,
                );
                self.restoring = restoring;
                self.login_busy = matches!(state, EtatConnexion::Connexion);
                if matches!(state, EtatConnexion::Connecte { .. }) {
                    self.session_ouverte = true;
                }
                if matches!(state, EtatConnexion::Deconnecte) && !deconnecte_avant {
                    self.session_ouverte = false;
                }
                if matches!(state, EtatConnexion::Connexion) && restauration {
                    // A resumption that reaches "Connexion" found a saved
                    // session, even when the server is missing.
                    self.session_ouverte = true;
                }
                if matches!(state, EtatConnexion::Connexion) && login_avant {
                    // Sign-in requested from the form: the saved session (if
                    // there was one) has just been erased.
                    self.session_ouverte = false;
                }
                self.open_deferred_invitation(window, cx);
                if matches!(state, EtatConnexion::Deconnecte) && !deconnecte_avant {
                    self.onboarding = None;
                    self.pending_onboarding = None;
                    self.login.reset_session();
                    self.incoming_links.rooms_seen = false;
                    self.incoming_links.resolving = None;
                    self.incoming_links.awaiting = None;
                    self.invite_pulse_primed = false;
                }
                if let EtatConnexion::Connecte { utilisateur, appareil, navigateur } = &state {
                    self.compte = Some((utilisateur.clone(), appareil.clone()));
                    self.own_preferences(
                        utilisateur,
                        session_connue(reprise_avant, session_avant),
                        window,
                        cx,
                    );
                    self.browser_account = *navigateur;
                    // An account may be waiting for the approval of an admin:
                    // the sign-in reads its state before it opens the
                    // assistant.
                    let onboarding = self.pending_onboarding.take();
                    self.login_connected(onboarding, window, cx);
                    self.connected_at = chrono::Utc::now().timestamp_millis();
                    self.backend.dispatch(Action::LoadProfile);
                    self.password
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    // The network is back: the failed media and previews are
                    // forgotten, and each message in error leaves again only
                    // once. A new failure waits for the next transition, so no
                    // resending loop.
                    self.image_failed.clear();
                    self.link_preview_failed.clear();
                    let retries: Vec<Action> = self
                        .pending
                        .iter_mut()
                        .filter_map(|pending| {
                            let action = retry_action(pending)?;
                            pending.error = None;
                            Some(action)
                        })
                        .collect();
                    for action in retries {
                        self.backend.dispatch(action);
                    }
                    cx.notify();
                    self.error = None;
                }
                if matches!(state, EtatConnexion::Deconnecte) {
                    // The identity of the account that was left must not
                    // survive an explicit sign-out.
                    self.compte = None;
                    // An addition in progress does not survive a change of
                    // account: job cancelled, staged copy and clip deleted.
                    self.cleanup_import_temps();
                    self.camera_background_requests.cancel();
                    // Voice drafts and generation belong to the previous
                    // account: nothing follows to the next one.
                    let fermeture = self.voice_panel_reinitialiser(window, cx);
                    self.voice_panel_fermeture(fermeture);
                    if self.overlay.as_ref().is_some_and(|o| {
                        matches!(
                            o.kind,
                            OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
                        )
                    }) {
                        self.overlay = None;
                        self.clear_import_bounds();
                    }
                    self.reset_admin();
                    self.stop_inline(window);
                    self.stop_player(window);
                    for image in [self.login_qr.take(), self.verification_qr.take()]
                        .into_iter()
                        .flatten()
                    {
                        let _ = window.drop_image(image);
                    }
                    self.profile_name = None;
                    self.profile_avatar = None;
                    self.history_loading = None;
                    self.history_failed = None;
                    self.history_fill_from = None;
                    self.rooms.clear();
                    self.server_navigation = None;
                    self.timelines.clear();
                    // The transcriptions of the previous account must neither
                    // show nor answer a request opened again after the
                    // reconnection.
                    self.transcripts.clear();
                    self.transcript_history.clear();
                    self.transcript_delete.clear();
                    self.transcript_supprimes.clear();
                    self.transcript_summary_reset();
                    self.cancel_transcript_end();
                    self.transcript_banner_dismissed = None;
                    self.transcription_ready.borrow_mut().take();
                    self.cancel_message_preview();
                    self.pins.clear();
                    self.pin_ui=Default::default();
                    self.chat_rows.clear();
                    self.list.reset(0);
                    self.image_gallery = None;
                    self.message_documents.clear();
                    self.poll_deadlines.clear();
                    self.expanded_voice_rooms.clear();
                    self.pending.clear();
                    self.reset_composer_files(window);
                    self.details.clear();
                    self.member_request = None;
                    self.members_fingerprint = 0;
                    self.members_rows.clear();
                    self.members_list.reset(0);
                    for handle in &self.members_band {
                        handle.set_offset(point(px(0.), px(0.)));
                    }
                    for handle in &self.members_columns {
                        handle.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    self.selecting_rooms.clear();
                    self.board_scope = None;
                    self.receipts.clear();
                    self.typing.clear();
                    self.sounds.clear();
                    self.memes.clear();
                    for (_, image) in self.images.drain() {
                        let _ = window.drop_image(image);
                    }
                    self.image_requests.clear();
                    self.image_budget = Default::default();
                    self.overlay = None;
                    // Token refused when resuming: the settings wait for the
                    // reconnection, another account will empty them.
                    if session_avant && !reprise_avant {
                        self.forget_account_preferences(window, cx);
                    }
                }
                if let EtatConnexion::Erreur { message } = &state {
                    // A session exists: the banner carries the error, not the
                    // global toast (otherwise it would repeat at each
                    // synchronisation).
                    if connection_banner::toast_erreur_connexion(
                        login_avant,
                        restauration,
                        self.session_ouverte,
                    ) && !self.login.entering()
                    {
                        self.set_error(message.clone());
                    }
                }
                self.connection = state;
                self.restore_composer_files();
            }
            Event::Rooms(rooms) => {
                self.rooms = rooms;
                self.incoming_links.rooms_seen = true;
                // Before `accept_knock_invites`, which empties `knocked`.
                self.announce_space_invitations(cx);
                // An invitation that answers a request to join is accepted at
                // once (the spaces would otherwise wait for a click).
                self.accept_knock_invites();
                // Resumes the persisted deletions: an interrupted queue leaves
                // again at the first list of rooms of the connected account.
                self.transcript_delete_resume_all(cx);
                // A transcription invitation may arrive during the call: the
                // rule is applied when the list changes.
                if !self.preview_mode
                    && self.voice.connected
                    && self
                        .rooms
                        .iter()
                        .any(|room| room.is_transcript && room.membership == "invite")
                {
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::TranscriptInvitesReevaluate);
                }
                // The synchronisation that follows a state mutation is when the
                // window can confirm the value sent: the preview is then read
                // again (at most once every two seconds).
                self.room_sync_refresh(window, cx);
                // Home has just lost its last room: go to the first space
                // rather than show an empty list.
                if self.leave_empty_home(None) {
                    self.persist();
                }
                // A ghost whose declaration has expired or changed no longer
                // needs its local witness.
                let moi = self.user_id().to_owned();
                if crate::call_witness::purger_disparus(
                    &mut self.preferences.call_witnesses,
                    &self.rooms,
                    &moi,
                ) {
                    self.persist();
                }
                if !self.startup_room_applied {
                    if let Some(room) = self
                        .rooms
                        .iter()
                        .find(|r| {
                            r.id == self.preferences.default_channel && r.membership == "join"
                        })
                        .cloned()
                    {
                        self.startup_room_applied = true;
                        self.select_room(room.id.clone(), window, cx);
                        if self.preferences.auto_join_voice && room.has_voice {
                            self.act(UiAction::JoinVoice(room.id), window, cx);
                        }
                    } else if !self.rooms.is_empty() && self.preferences.default_channel.is_empty()
                    {
                        self.startup_room_applied = true;
                    }
                }
                if !self.rooms.is_empty() {
                    let active_valid = self.preferences.active_room.as_ref().is_some_and(|id| {
                        self.rooms
                            .iter()
                            .any(|r| &r.id == id && r.membership == "join")
                    });
                    if active_valid {
                        if let Some(room) = self
                            .preferences
                            .active_room
                            .clone()
                            .filter(|room| !self.details.contains_key(room))
                        {
                            self.select_room(room, window, cx);
                        }
                    } else if let Some(room) = self
                        .rooms
                        .iter()
                        .filter(|r| !salon_masque(r) && !r.is_space && !r.is_soundboard && r.membership == "join")
                        .max_by_key(|r| r.last_activity)
                        .map(|r| r.id.clone())
                    {
                        self.select_room(room, window, cx);
                    }
                }
            }
            Event::Timeline(timeline) => {
                self.admin_notice(&timeline, window, cx);
                // Sound or meme added, changed or deleted elsewhere (another
                // member, another device): the board is read again, even with
                // the panel closed. Otherwise a deleted card would stay in the
                // list, and a click would still play it for the whole call.
                if !self.preview_mode
                    && self.board_room.as_deref() == Some(timeline.salon.as_str())
                {
                    self.schedule_board_reload(cx);
                }
                if !self.preview_mode && self.preferences.active_room.as_deref()==Some(timeline.salon.as_str())
                    && self.preferences.panels.iter().any(|p|p=="pins")
                    && (!self.pins.contains_key(&timeline.salon) || self.timelines.get(&timeline.salon).is_some_and(|t|t.epingles!=timeline.epingles)) {
                    self.backend.dispatch(Action::Pins(timeline.salon.clone()));
                }
                if self.image_gallery.as_ref().is_some_and(|g|g.room==timeline.salon && !g.current_exists(&timeline.messages)) {
                    self.close_image_gallery(window);
                }
                if self.inline.as_ref().is_some_and(|p|!p.detached && p.room == timeline.salon && !timeline.messages.iter().any(|m|m.event_id == p.event && m.attachments.as_ref().is_some_and(|a|a.iter().any(|a|a.id == p.attachment)))) {
                    self.stop_inline(window);
                }
                self.notify_new_message(&timeline, window);
                if !self.preview_mode
                    && (self.preferences.active_room.as_ref() == Some(&timeline.salon)
                        || self.voice.room.as_ref() == Some(&timeline.salon)
                        || self.rooms.iter().any(|r| r.id == timeline.salon && r.is_dm))
                {
                    // Message sound: same exclusion as the alert: nothing in
                    // the administration room, nothing for the bot nor in a
                    // room where it answers.
                    let poke = timeline.messages.iter().find(|m| {
                        m.msgtype.as_deref() == Some("m.poke")
                            && m.sender_id != self.user_id()
                            && m.ts >= self.connected_at
                            && !self.timelines.get(&timeline.salon).is_some_and(|old| {
                                old.messages.iter().any(|p| p.event_id == m.event_id)
                            })
                    });
                    if let Some(poke) = poke
                        && crate::notifications::should_cue(
                            self.message_context(&timeline.salon, &poke.sender_id),
                        )
                    {
                        self.backend.voice.play_cue(crate::cues::Cue::Poke);
                    }
                }
                let active = self.preferences.active_room.as_ref() == Some(&timeline.salon);
                let old = self
                    .timelines
                    .get(&timeline.salon)
                    .map(|t| t.messages.as_slice())
                    .unwrap_or(&[]);
                let new_rows = active.then(|| self.chat_groups(&timeline.messages));
                let changed = new_rows.as_ref().and_then(|rows| {
                    let before: Vec<_> = self.chat_rows.iter().map(|r| &old[r.clone()]).collect();
                    let after: Vec<_> = rows.iter().map(|r| &timeline.messages[r.clone()]).collect();
                    chat::changed_rows(&before, &after)
                });
                let had_pending_rows = self.list.item_count() != self.chat_rows.len();
                let scroll = self.list.logical_scroll_top();
                let anchor = active
                    .then(|| {
                        self.chat_rows.get(scroll.item_ix)
                            .and_then(|range| self.active_messages().get(range.start))
                            .map(|message| message.event_id.clone())
                    })
                    .flatten();
                self.pending.retain(|pending| {
                    pending.room != timeline.salon
                        || !timeline.messages.iter().any(|message| {
                            message.transaction_id.as_deref() == Some(&pending.transaction)
                                || pending.server_event.as_ref() == Some(&message.event_id)
                                || (pending.edit.as_ref() == Some(&message.event_id)
                                    && pending.text == message.text)
                        })
                });
                let salon = timeline.salon.clone();
                self.timelines.insert(salon.clone(), timeline);
                // Before the marker of the room moves: a thread seen for the
                // first time starts from the current marker of the room.
                self.init_thread_markers(&salon);
                if active {
                    self.fill_history(&salon);
                    // The marker follows the view: what arrives in the open
                    // room is never counted as unread.
                    self.mark_room_read(&salon);
                    // Message of someone else while the history is being read
                    // further up: the "go to the bottom" arrow carries the red
                    // dot. The view does not move (the anchor below puts it
                    // back).
                    if !self.chat_at_bottom()
                        && self
                            .timelines
                            .get(&salon)
                            .and_then(|timeline| timeline.messages.last())
                            .is_some_and(|message| message.sender_id != self.user_id())
                    {
                        self.chat_new_below = true;
                    }
                    self.chat_rows = new_rows.unwrap();
                    #[cfg(debug_assertions)]
                    self.trace_chat_rows();
                    if had_pending_rows
                        || self
                            .pending
                            .iter()
                            .any(|p| self.preferences.active_room.as_ref() == Some(&p.room))
                    {
                        self.refresh_list();
                    } else if let Some((range, count)) = changed {
                        self.list.splice(range, count);
                    }
                    let resolved = anchor
                        .as_ref()
                        .and_then(|anchor| {
                            self.active_messages()
                                .iter()
                                .position(|message| message.event_id == *anchor)
                        })
                        .and_then(|index| albums::row_for_message(&self.chat_rows, index));
                    #[cfg(debug_assertions)]
                    if self.preview_mode {
                        let _ = std::fs::write(
                            self.backend.directory.join("preview-chat-anchor.json"),
                            json!({
                                "scroll_item": scroll.item_ix,
                                "offset_in_item": f32::from(scroll.offset_in_item),
                                "anchor": anchor,
                                "resolved": resolved,
                                "item_count": self.list.item_count(),
                                "rows": self.chat_rows.len(),
                            })
                            .to_string(),
                        );
                    }
                    if let Some(index) = resolved {
                        self.list.scroll_to(ListOffset {
                            item_ix: index,
                            offset_in_item: scroll.offset_in_item,
                        });
                    }
                } else {
                    return;
                }
            }
            Event::Details { room, details } => {
                self.selecting_rooms.remove(&room);
                match details {
                    Ok(mut details) => {
                        details.membres.sort_by(|a, b| {
                            b.power_level
                                .cmp(&a.power_level)
                                .then(a.display_name.cmp(&b.display_name))
                        });
                        self.details.insert(room, Arc::new(details));
                        self.sync_voice_display_names();
                    }
                    Err(error) => self.set_error(error),
                }
            }
            Event::MembersChanged(room) => self.refresh_member_details(room),
            Event::Typing(typing) => {
                let active = self.preferences.active_room.as_ref() == Some(&typing.salon);
                self.typing.insert(
                    typing.salon,
                    typing
                        .personnes
                        .into_iter()
                        .filter(|p| p.id != self.user_id())
                        .map(|p| p.nom)
                        .collect(),
                );
                if !active {
                    return;
                }
            }
            Event::Receipts(receipts) => {
                let active = self.preferences.active_room.as_ref() == Some(&receipts.salon);
                self.receipts.insert(receipts.salon.clone(), receipts);
                if !active {
                    return;
                }
            }
            Event::Pins { room, pins } => {
                self.pin_ui.errors.remove(&room);
                self.pins.insert(room.clone(), Arc::new(pins.into_iter().map(pins::PinRow::new).collect()));
                if self.preferences.active_room.as_deref()!=Some(room.as_str()) {return;}
            }
            Event::PinsFailed {room,message}=> {
                self.pin_ui.errors.insert(room.clone(),message);
                if self.preferences.active_room.as_deref()!=Some(room.as_str()) {return;}
            }
            Event::MessageRead {request,room,event,result}=>self.message_read(request,room,event,result),
            Event::Sion(event) => {
                if event.type_ == "com.sion.voice_kick"
                    && self.voice.room.as_ref() == Some(&event.salon)
                {
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::ModerationEvent(event.clone()));
                }
                if event.type_ == sion_matrix::TYPE_SUPPRIME {
                    // Tombstone: leave, forget and remove the session from the
                    // history, live as well as at the synchronisation.
                    self.transcript_session_deleted(&event, cx);
                } else if event.type_ == crate::transcription::V2_MARKER_EVENT_TYPE {
                    // v2 projection -> v1 marker for the banner and the display
                    // history. The link is the authoritative source; the v2
                    // start alone shows nothing.
                    if let Some(mapped) = crate::transcription::marker_as_session_event(&event) {
                        let entries = self.transcripts.entry(event.salon.clone()).or_default();
                        if !entries.iter().any(|entry| entry.event_id == mapped.event_id) {
                            entries.push(mapped);
                        }
                        if entries.len() > 2000 {
                            entries.drain(..entries.len() - 2000);
                        }
                    }
                } else if event.type_ == "com.sion.transcript"
                    || event.type_ == "com.sion.transcript.session"
                    || event.type_ == "com.sion.transcript.summary"
                {
                    let entries = self.transcripts.entry(event.salon.clone()).or_default();
                    if !entries.iter().any(|entry| entry.event_id == event.event_id) {
                        entries.push(event);
                    }
                    if entries.len() > 2000 {
                        entries.drain(..entries.len() - 2000);
                    }
                } else if (event.content.get("com.sion.soundboard").is_some()
                    || event.content.get("com.sion.meme").is_some())
                    && self
                        .preferences
                        .panels
                        .iter()
                        .any(|panel| panel == "soundboard" || panel == "memeboard")
                    {
                        self.backend.dispatch(Action::Query {
                            id: 0,
                            kind: Query::Boards,
                            room: self.board.clone().unwrap_or_default(),
                            term: String::new(),
                        });
                    }
            }
            Event::TranscriptHistory {
                request,
                room,
                result,
            } => {
                // Only the answer to the request in flight (same id, same room)
                // is accepted: another room, an older attempt or an answer from
                // before a sign-out neither ends the current loading nor fills
                // the cache again.
                let Some(result) = self.transcript_history.resolve(request, &room, result) else {
                    return;
                };
                if let Ok(events) = result {
                    // The v2 markers become the v1 projection that the banner
                    // and the history can read (as live).
                    let events: Vec<_> = events
                        .into_iter()
                        .flat_map(|event| {
                            if event.type_ == crate::transcription::V2_MARKER_EVENT_TYPE {
                                crate::transcription::marker_as_session_event(&event)
                                    .into_iter()
                                    .collect::<Vec<_>>()
                            } else {
                                vec![event]
                            }
                        })
                        .collect();
                    // Merge, not replacement: live segments may have arrived
                    // after the request (and an id must only exist once).
                    let merged = transcripts::merge_history(
                        self.transcripts.remove(&room).unwrap_or_default(),
                        events,
                    );
                    self.transcripts.insert(room, merged);
                }
                // On a failure, the cache stays intact; the local error state
                // is already set by `resolve` and the Retry button sends a new
                // request.
            }
            Event::TranscriptSummaryPublished {
                request,
                room,
                session,
                result,
            } => {
                // Success: a local event joins the cache of the session room so
                // that the reading does not wait for the echo. Failure: the
                // local result stays, the error offers "Retry".
                self.transcript_summary_published(request, &room, &session, result);
            }
            Event::TranscriptDeleteFacts {
                request,
                room,
                result,
            } => {
                self.transcript_delete_faits_arrives(request, room, result, cx);
                cx.notify();
            }
            Event::TranscriptRedacted {
                request,
                room,
                event,
                issue,
            } => {
                self.transcript_delete_redacted(request, room, event, issue, cx);
                cx.notify();
            }
            Event::TranscriptDeleteStep {
                request,
                room,
                step,
                result,
            } => {
                self.transcript_delete_step_arrive(request, room, step, result, cx);
                cx.notify();
            }
            Event::Trust(trust) => {
                let was_active = self
                    .trust
                    .as_ref()
                    .is_some_and(|old| account_devices::verification_active(old.etape));
                if self.trust.as_ref().and_then(|old| old.qr.as_ref()) != trust.qr.as_ref() {
                    if let Some(old) = self.verification_qr.take() {
                        let _ = window.drop_image(old);
                    }
                    if let Some(payload) = &trust.qr {
                        let id = self.next_request();
                        self.qr_request = Some(id);
                        self.backend.dispatch(Action::VerificationQr {
                            id,
                            payload: payload.clone(),
                        });
                    } else {
                        self.qr_request = None;
                    }
                }
                let active = account_devices::verification_active(trust.etape);
                // A request that starts unfolds the banner (outside the Account
                // panel).
                if active && !was_active {
                    self.verification_expanded = true;
                    self.verification_dismissed = false;
                }
                // The connected phone asks for its verification: the QR dialog
                // gives way to the banner.
                if active && (self.login_qr.is_some() || self.login_qr_connected.is_some()) {
                    self.close_login_qr(window);
                    // The panel closes to let the banner show.
                    self.overlay = None;
                    self.previous_overlay = None;
                    self.verification_expanded = true;
                }
                self.trust = Some(trust);
            }
            Event::Boards {
                board,
                room,
                sounds,
                memes,
                can_upload,
            } if board == self.board => {
                self.board_room = room;
                self.sounds = sounds;
                self.memes = memes;
                self.board_can_upload = can_upload;
                self.refresh_board_shortcuts();
                // Rights or gallery read again: the form survives neither a
                // loss of the writing right nor a change of board.
                let fermeture = self.voice_panel_invalider(self.board_can_upload);
                if fermeture.generation.is_some() || fermeture.reference.is_some() {
                    self.voice_panel_fermeture(fermeture);
                    cx.notify();
                }
            }
            Event::Boards { .. } => {}
            Event::CueImported { key, settings } => {
                self.preferences.voice_sounds.insert(key, settings);
                self.persist();
                self.sync_voice_settings();
            }
            Event::LinkPreview { url, preview } => {
                if preview.is_some() {
                    self.link_preview_failed.forget(&url);
                }
                if let Some(entry) = self.link_previews.get_mut(&url) {
                    *entry = preview;
                }
                if self.link_previews.get(&url).is_some_and(Option::is_none) {
                    // Failure: the entry goes (`None` never means "final"), and
                    // the `ready` guard prevents any new request before the
                    // short cooldown of a preview.
                    self.link_previews.remove(&url);
                    self.link_preview_failed.note(&url);
                }
                if self.preferences.link_previews {
                    for (i, message) in self.active_messages().iter().enumerate() {
                        if crate::links::first_url(&message.text).as_deref() == Some(url.as_str())
                            && let Some(row) = albums::row_for_message(&self.chat_rows, i) {
                                self.list.splice(row..row + 1, 1);
                            }
                    }
                }
            }
            Event::ToolPath { tool, path } => {
                if let Some(field) = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == tool))
                {
                    field
                        .input.set_value(path.clone(), window, cx);
                }
                if tool == "yt-dlp" {
                    self.preferences.ytdlp_path = path;
                }
                self.persist();
            }
            Event::BoardTested { request, result } => {
                if let Some(overlay) = &mut self.overlay
                    && overlay.data["test_request"].as_u64() == Some(request) {
                        overlay.data["testing"] = json!(false);
                        overlay.error = result.err();
                    }
            }
            Event::Gifs { request, result } => {
                if let Some(picker) = &mut self.emoji_picker
                    && picker.request == request && picker.gif {
                        picker.gif_loading = false;
                        picker.task_finished();
                        match result {
                            Ok(gifs) => picker.gifs = gifs,
                            Err(error) => picker.gif_error = Some(error),
                        }
                    }
            }
            Event::Completed { id, data } => {
                if data["media_cache_purged"] == true {
                    self.opening_media = None;
                    self.stop_player(window);
                    for (_, image) in self.images.drain() {
                        let _ = window.drop_image(image);
                    }
                    self.image_requests.clear();
                    self.image_budget = Default::default();
                }
                if let Some(file) = data["import_preview"]["file"].as_str()
                    && self.overlay.as_ref().and_then(|o| o.request) != Some(id) {
                        self.backend.dispatch(Action::DiscardImport(file.into()));
                        return;
                    }
                if let Some(menu) = &mut self.member_menu
                    && menu.request == id {
                        menu.data = data;
                        cx.notify();
                        return;
                    }
                // A request to join opens nothing (not in yet); a joined space
                // is chosen in the rail.
                let knocked = data["knocked"] == true;
                let joined_space = data["space"] == true && !knocked;
                let created_room = data
                    .get("room")
                    .and_then(Value::as_str)
                    .filter(|_| !knocked && !joined_space)
                    .map(str::to_owned);
                if joined_space
                    && let Some(space) = data["room"].as_str() {
                        self.preferences.active_space = Some(space.into());
                        self.persist();
                    }
                if knocked
                    && let Some(room) = data["room"].as_str() {
                        self.remember_knock(room);
                    }
                if let Some(space) = data.get("space").and_then(Value::as_str) {
                    self.preferences.active_space = Some(space.into());
                    self.persist();
                }
                let completed_device_removal = self.overlay.as_ref().is_some_and(|overlay| {
                    overlay.request == Some(id)
                        && matches!(overlay.kind, OverlayKind::Form(FormKind::RemoveDevice))
                });
                let import_overlay = self.overlay.as_ref().filter(|overlay| {
                    overlay.request == Some(id)
                        && matches!(
                            overlay.kind,
                            OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
                        )
                });
                let import_metadata = import_overlay.and_then(|_| data.get("import").cloned());
                let import_preview_data =
                    import_overlay.and_then(|_| data.get("import_preview").map(|_| data.clone()));
                let import_published =
                    import_overlay.is_some() && data.get("import_published").is_some();
                let import_cancelled =
                    import_overlay.is_some() && data.get("import_cancelled").is_some();
                let edit_saved = data.is_null()
                    && self.overlay.as_ref().is_some_and(|overlay| {
                        overlay.request == Some(id)
                            && matches!(
                                overlay.kind,
                                OverlayKind::Form(FormKind::EditSound | FormKind::EditMeme)
                            )
                    });
                let completed_data_is_null = data.is_null();
                // "Unblock" returns nothing: the list is read again, otherwise
                // the unblocked person would stay displayed until "Refresh".
                let completed_unignore = data.is_null()
                    && self.overlay.as_ref().is_some_and(|overlay| {
                        overlay.request == Some(id)
                            && matches!(overlay.kind, OverlayKind::Page(Page::Ignored))
                    });
                if let Some(overlay) = &mut self.overlay
                    && overlay.request == Some(id) {
                        overlay.request = None;
                        overlay.error = None;
                        if matches!(overlay.kind, OverlayKind::Form(_))
                            && data.get("key").is_none()
                            && data.get("reply").is_none()
                            && data.get("local_audio").is_none()
                            && data.get("conservation").is_none()
                            && data.get("conservation_preview").is_none()
                            && data.get("import").is_none()
                            && data.get("import_preview").is_none()
                            && data.get("import_cancelled").is_none()
                            && data.get("import_published").is_none()
                        {
                            let room = data
                                .get("room")
                                .and_then(Value::as_str)
                                .filter(|_| !knocked && !joined_space)
                                .map(str::to_owned);
                            self.overlay = self.previous_overlay.take();
                            self.notice = Some((
                                if knocked {
                                    t("gpui.access.requestSent")
                                } else {
                                    t("gpui.ui.changes_saved")
                                }
                                .into(),
                                Instant::now(),
                            ));
                            if let Some(room) = room {
                                self.select_room(room, window, cx);
                            }
                        } else if data.is_null() {
                            if !matches!(
                                overlay.kind,
                                OverlayKind::Form(FormKind::EditSound | FormKind::EditMeme)
                            ) {
                                overlay.success = Some(t("gpui.ui.changes_saved").into());
                            }
                        } else if data.get("import_preview").is_some() {
                            // The preparation keeps the draft (source, ranges)
                            // and does not overwrite the metadata.
                            overlay.data["import_preview"] = data["import_preview"].clone();
                            overlay.data["import_fields"] = data["import_fields"].clone();
                        } else if (matches!(
                            overlay.kind,
                            OverlayKind::Page(
                                Page::Admin | Page::About | Page::Models | Page::ChatSettings
                            )
                        ) || data["settings_patch"] == true)
                            && overlay.data.is_object()
                            && data.is_object()
                        {
                            for (key, value) in data.as_object().unwrap() {
                                overlay.data[key] = value.clone();
                            }
                            if data["media_cache_purged"] == true {
                                overlay.flags.insert("purge-confirm", false);
                            }
                        } else if data.get("import_cancelled").is_none()
                            && data.get("import_published").is_none()
                            && data.get("import").is_none()
                        {
                            overlay.data = data;
                        }
                    }
                if let Some(metadata) = import_metadata {
                    self.apply_import_metadata(&metadata, window, cx);
                }
                if let Some(data) = import_preview_data {
                    self.apply_import_preview(id, &data, window, cx);
                }
                if import_cancelled {
                    let mut draft = self.import_draft();
                    draft.clear_prepared();
                    draft.job = None;
                    self.store_import_draft(&draft);
                }
                if import_published {
                    self.finish_import_success(window, cx);
                }
                if edit_saved {
                    self.overlay = self.previous_overlay.take();
                    self.notice =
                        Some((t("gpui.ui.changes_saved").into(), Instant::now()));
                    cx.notify();
                }
                if let Some(room) = created_room {
                    self.select_room(room, window, cx);
                }
                if self.name_saving && completed_data_is_null {
                    self.name_saving = false;
                    self.account_notice = Some((true, t("settings.profileSaved").to_owned()));
                }
                if completed_device_removal {
                    self.account_notice = Some((true, t("settings.sessionDeleted").to_owned()));
                    // Read the sessions again after a deletion: without this
                    // the deleted line would stay.
                    if self
                        .overlay
                        .as_ref()
                        .is_some_and(|overlay| matches!(overlay.kind, OverlayKind::Page(Page::Devices)))
                    {
                        self.overlay_query(Query::Devices, String::new());
                    }
                }
                if completed_unignore {
                    self.overlay_query(Query::Ignored, String::new());
                }
            }
            Event::Failed { id, message } => {
                if id == Some(0) {
                    self.board_scope = None;
                }
                if id.is_none() && self.login.entering() {
                    self.login_failed(message, window, cx);
                    cx.notify();
                    return;
                }
                // New password refused: the rule in question, in plain words.
                let message = login::password_error(message);
                self.restoring = false;
                self.login_busy = false;
                let failed_remove_device = self.overlay.as_ref().is_some_and(|overlay| {
                    id.is_some()
                        && overlay.request == id
                        && matches!(overlay.kind, OverlayKind::Form(FormKind::RemoveDevice))
                });
                let failed_login_qr = self.overlay.as_ref().is_some_and(|overlay| {
                    id.is_some()
                        && overlay.request == id
                        && matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr))
                });
                let failed_import = self.overlay.as_ref().is_some_and(|overlay| {
                    id.is_some()
                        && overlay.request == id
                        && matches!(
                            overlay.kind,
                            OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
                        )
                });
                if failed_remove_device {
                    self.account_notice =
                        Some((false, t("settings.errorDeleteSession").to_owned()));
                }
                if let Some(overlay) = &mut self.overlay {
                    if id.is_some() && overlay.request == id {
                        overlay.request = None;
                        overlay.error = Some(if failed_login_qr {
                            if message.to_ascii_lowercase().contains("password")
                                || message.to_ascii_lowercase().contains("forbidden")
                            {
                                t("qr.wrongPassword").to_owned()
                            } else {
                                t_args("qr.tokenError", &[("error", message)])
                            }
                        } else {
                            message
                        });
                    } else {
                        self.set_error(message);
                    }
                } else {
                    self.set_error(message);
                }
                if failed_import {
                    self.import_failed(cx);
                }
            }
            Event::Sent {
                room,
                transaction,
                event,
            } => {
                if let Some(pending) = self
                    .pending
                    .iter_mut()
                    .find(|p| p.room == room && p.transaction == transaction)
                {
                    pending.server_event = Some(event);
                }
            }
            Event::SendFailed {
                room,
                transaction,
                message,
            } => {
                if !note_send_failed(&mut self.pending, &room, &transaction, &message) {
                    self.set_error(message);
                }
            }
            Event::Notice(message) => {
                self.notice = Some((message, Instant::now()));
            }
            Event::Preferences(mut preferences) => {
                // An imported profile does not carry the browser profiles:
                // those of this device stay.
                preferences.video_sites = std::mem::take(&mut self.preferences.video_sites);
                self.preferences = *preferences;
                self.palette = Palette::new(&self.preferences);
                self.transcription_ready.borrow_mut().take();
                Theme::change(
                    if self.preferences.dark {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    Some(window),
                    cx,
                );
                self.persist();
                self.notice = Some((t("gpui.ui.profile_imported").into(), Instant::now()));
                component_theme(&self.preferences, cx);
                self.refresh_language(window, cx);
            }
            Event::AsrInstalled { preset, path } => {
                // Installation, selection or deletion: invalidate even when the
                // preset does not change, otherwise a deleted model would leave
                // the button available on a stale cache.
                self.transcription_ready.borrow_mut().take();
                if self.preferences.transcription_preset == preset {
                    self.preferences.transcription_model = path;
                    self.persist();
                    self.sync_voice_settings();
                }
            }
            Event::TtsEngine(path) => {
                self.preferences.tts_engine = Some(path);
                self.persist();
            }
            Event::CameraBackground { request, result } => {
                // A result of a replaced request, a closed dialog or an older
                // session touches nothing.
                if !self.camera_background_requests.accept(request) {
                    return;
                }
                match result {
                    Ok(imported) => {
                        if let Some(modal) = self.camera_modal.as_mut() {
                            modal.local_error = None;
                        }
                        // Same versioned path as the panel: the imported
                        // background is applied and named in a single version.
                        // Nothing is persisted before the ACK of the engine.
                        let next = crate::camera_effects_service::patch(
                            self.camera_effects.editing.clone(),
                            "background",
                            json!("image"),
                        );
                        let next = crate::camera_effects_service::patch(
                            next,
                            "backgroundPath",
                            json!(imported.path.to_string_lossy()),
                        );
                        let next = crate::camera_effects_service::patch(
                            next,
                            "backgroundName",
                            json!(imported.name),
                        );
                        self.apply_camera_effects_value(next, cx);
                    }
                    Err(crate::camera_import::Failure::Cancelled) => cx.notify(),
                    Err(crate::camera_import::Failure::Message(key)) => {
                        let message = t(key).to_owned();
                        if let Some(modal) = self.camera_modal.as_mut() {
                            modal.local_error = Some(message.clone());
                        }
                        self.camera_effects_apply_error = Some(message);
                        cx.notify();
                    }
                }
            }
            Event::Progress {
                id,
                operation,
                percent,
            } => {
                if let Some(overlay) = &mut self.overlay
                    && overlay.request == Some(id) {
                        overlay.success =
                            Some(if matches!(overlay.kind, OverlayKind::Page(Page::About)) {
                                format!("{} {percent} %", t("gpui.advanced.installing"))
                            } else {
                                format!("{operation} : {percent} %")
                            });
                    }
            }
            Event::ShortcutsActive(generation, active) => {
                if crate::shortcuts::is_current(generation) {
                    self.shortcuts_active = active;
                    if !active {
                        self.act(UiAction::Push(false), window, cx);
                    }
                }
            }
            Event::ShortcutsRefused(generation, refused) => {
                if crate::shortcuts::is_current(generation) && self.refused_shortcuts != refused {
                    self.refused_shortcuts = refused;
                    cx.notify();
                }
            }
            Event::Shortcut {
                generation,
                action,
                pressed,
            } => {
                if crate::shortcuts::is_current(generation) {
                    match (action.as_str(), pressed) {
                        ("mute", true) => self.act(UiAction::Mute, window, cx),
                        ("deafen", true) => self.act(UiAction::Deafen, window, cx),
                        ("push", pressed) => self.act(UiAction::Push(pressed), window, cx),
                        (action, true) => {
                            self.run_board_shortcut(action, window, cx);
                        }
                        _ => {}
                    }
                }
            }
            Event::OpenFile {
                request,
                path,
                name,
            } => {
                if self.inline_file(request,path.clone()) { cx.notify();return }
                if self.opening_media != Some(request) {
                    return;
                }
                // Preserve the original filename rather than showing a cache key.
                self.open_file(path, Some(name), window, cx);
            }
            // Always consumed earlier by `image_copied_event`.
            Event::ImageCopied { .. } => {}
            Event::MediaFailed { request, message } => {
                if self.inline_failed(request,message.clone()) { cx.notify();return }
                if self.opening_media != Some(request) {
                    return;
                }
                self.opening_media = None;
                // A gallery whose picture fails must not stay stuck on a veil
                // without content nor a useful control.
                if self.image_gallery.is_some() {
                    self.image_gallery = None;
                    // Detached preview: give the original surface back instead
                    // of leaving the timeline without the viewer that opened
                    // it.
                    if self.overlay.is_none() {
                        self.overlay = self.previous_overlay.take();
                    }
                }
                self.set_error(message);
            }
            Event::PlayerOpened { request, player } => {
                if self.inline_opened(request,player.clone()) {self.inline_tick(player.id,window);cx.notify();return }
                if self.opening_media != Some(request) {
                    player.stop();
                    return;
                }
                self.opening_media = None;
                if let Some(error) = player.error() {player.stop();self.error=Some(error);cx.notify();return;}
                let _ = player.audio.set_gain(self.player_gain);
                player.set_paused(false);
                self.stop_player(window);
                self.overlay = Some(Overlay {
                    title: self.player_title.clone().unwrap_or_else(|| {
                        player
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into()
                    }),
                    kind: OverlayKind::Player(player),
                    room: String::new(),
                    target: String::new(),
                    fields: vec![],
                    flags: BTreeMap::new(),
                    data: Value::Null,
                    request: None,
                    error: None,
                    success: None,
                });
            }
            Event::PlayerTick(id) => {
                self.inline_tick(id,window);
                self.import_video_tick(id, window);
                if let Some(Overlay {
                    kind: OverlayKind::Player(player),
                    ..
                }) = &self.overlay
                    && player.id == id
                        && let Some(mut image) = player.take_frame() {
                            if let Some(old) = &self.player_image {
                                let reused = Arc::get_mut(&mut image)
                                    .is_some_and(|next| window.reuse_image(old, next));
                                if !reused {
                                    let _ = window.drop_image(old.clone());
                                }
                            }
                            self.player_image = Some(image);
                        }
            }
            Event::PreviewImage {
                request,
                image,
                name,
                path,
            } => {
                if self.opening_media != Some(request) {
                    return;
                }
                self.opening_media = None;
                self.overlay = Some(Overlay {
                    title: name.clone(),
                    kind: OverlayKind::Image { image, name },
                    room: String::new(),
                    target: format!("local:{}", path.display()),
                    fields: vec![],
                    flags: BTreeMap::new(),
                    data: Value::Null,
                    request: None,
                    error: None,
                    success: None,
                });
            }
            Event::Image { url, image } => {
                if image.is_none() {
                    // Failure: the URL leaves the requests in flight and is
                    // only requested again after the cooldown (or at the
                    // reconnection), instead of staying blocked until a
                    // restart.
                    self.image_requests.remove(&url);
                    self.image_failed.note(&url);
                }
                if let Some(image) = image {
                    self.image_failed.forget(&url);
                    if let Some(old) = self.images.insert(url.clone(), image) {
                        let _ = window.drop_image(old);
                    }
                    let image = self.images.get(&url).unwrap();
                    let size = image.size(0);
                    let bytes =
                        u32::from(size.width) as usize * u32::from(size.height) as usize * 4;
                    for key in self.image_budget.insert(url.clone(), bytes) {
                        if let Some(image) = self.images.remove(&key) {
                            let _ = window.drop_image(image);
                        }
                        self.image_requests.remove(&key);
                    }
                    self.note_turned_image(&url, u32::from(size.width), u32::from(size.height));
                }
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-images.json"),
                        json!({"requests":self.image_load_count,"loaded":self.images.len(),"bytes":self.image_budget.bytes()}).to_string(),
                    );
                }
            }
            Event::Voice(crate::voice::VoiceEvent::State(ref state)) if self.voice == **state => {
                return;
            }
            Event::Voice(event) => self.receive_voice(event, window, cx),
        }
        cx.notify();
    }

    /// Current Matrix identity: that of `Connecte`, otherwise the last known
    /// one: a cut or a reconnection must not erase the workspace.
    fn compte(&self) -> Option<(&str, &str)> {
        match &self.connection {
            EtatConnexion::Connecte {
                utilisateur,
                appareil,
                ..
            } => Some((utilisateur, appareil)),
            _ => self
                .compte
                .as_ref()
                .map(|(utilisateur, appareil)| (utilisateur.as_str(), appareil.as_str())),
        }
    }

    fn user_id(&self) -> &str {
        self.compte().map_or("", |(utilisateur, _)| utilisateur)
    }

    /// What must be known about a message to decide whether to announce it: no
    /// alert in the administration room, nor in a room where the bot answers,
    /// nor for a message of the bot.
    fn message_context<'a>(
        &'a self,
        room: &'a str,
        sender: &'a str,
    ) -> crate::notifications::MessageContext<'a> {
        crate::notifications::MessageContext {
            room,
            admin_room: self.admin_salon(),
            bot_present: self.admin_bot_in_room(room),
            sender,
            transcript: self
                .rooms
                .iter()
                .find(|salon| salon.id == room)
                .is_some_and(salon_masque),
        }
    }

    /// Does the administration bot answer in this room? The loaded details of
    /// the room and its timeline are enough, and recognise the command room as
    /// well as the direct message of the bot even before it was opened.
    fn admin_bot_in_room(&self, room: &str) -> bool {
        self.details.get(room).is_some_and(|details| {
            details
                .membres
                .iter()
                .any(|member| crate::notifications::is_admin_bot(&member.user_id))
        }) || self.timelines.get(room).is_some_and(|timeline| {
            timeline
                .messages
                .iter()
                .any(|message| crate::notifications::is_admin_bot(&message.sender_id))
        })
    }

    fn notify_new_message(&self, timeline: &FilSalon, window: &Window) {
        if self.preview_mode
            || window.is_window_active()
            || self.preferences.notification_mode == "off"
        {
            return;
        }
        let Some(room) = self.rooms.iter().find(|room| room.id == timeline.salon) else {
            return;
        };
        let old = self.timelines.get(&timeline.salon);
        let Some(message) = timeline.messages.iter().rev().find(|message| {
            message.sender_id != self.user_id()
                && message.ts >= self.connected_at
                && !old.is_some_and(|old| {
                    old.messages
                        .iter()
                        .any(|previous| previous.event_id == message.event_id)
                })
        }) else {
            return;
        };
        let mention = message
            .text
            .contains(self.user_id().split(':').next().unwrap_or_default())
            || message
                .formatted_body
                .as_ref()
                .is_some_and(|html| html.contains(self.user_id()));
        let reply_to_me = message.reply_to.as_ref().is_some_and(|reply| {
            old.is_some_and(|timeline| {
                timeline.messages.iter().any(|previous| {
                    previous.event_id == reply.event_id && previous.sender_id == self.user_id()
                })
            })
        });
        // Threads: a reply in a followed thread notifies like a reply; the
        // fallback quote of a thread that is not followed is not one.
        let reply = match &message.thread {
            Some(thread) => {
                let reads = self.thread_reads(&timeline.salon);
                threads::thread_activity(&timeline.messages, &thread.root_id, &reads).followed
                    || (!thread.falling_back && reply_to_me)
            }
            None => reply_to_me,
        };
        let voice = self.voice.room.as_ref() == Some(&timeline.salon);
        if !crate::notifications::should_alert(
            self.message_context(&timeline.salon, &message.sender_id),
            &self.preferences.notification_mode,
            room.is_dm,
            mention,
            reply,
            voice,
        ) {
            return;
        }
        let body = if self.preferences.notification_preview {
            message.text.chars().take(240).collect::<String>()
        } else {
            t("gpui.ui.new_message").into()
        };
        let title = format!("{} · {}", message.user, room.name);
        let target = crate::notifications::Target {
            user: self.user_id().into(),
            room: timeline.salon.clone(),
            event: message.event_id.clone(),
        };
        let backend = self.backend.clone();
        self.backend.runtime.spawn(async move {
            if let Err(error) = backend
                .notifications
                .show(
                    &backend.directory,
                    backend.events.clone(),
                    &title,
                    &body,
                    target,
                )
                .await
            {
                log::warn!("Notification : {error}");
            }
        });
    }
    fn active_room(&self) -> Option<&Salon> {
        self.preferences
            .active_room
            .as_ref()
            .and_then(|id| self.rooms.iter().find(|room| &room.id == id))
    }
    fn active_messages(&self) -> &[Message] {
        self.preferences
            .active_room
            .as_ref()
            .and_then(|id| self.timelines.get(id))
            .map(|timeline| timeline.messages.as_slice())
            .unwrap_or(&[])
    }
    fn can_write(&self) -> bool {
        self.preferences
            .active_room
            .as_ref()
            .and_then(|id| self.details.get(id))
            .is_some_and(|details| details.peut_ecrire)
    }
    /// True only when a dialog really covers the chat.
    ///
    /// To use wherever a gesture of the chat or of the composer is disabled:
    /// the Settings and Account side panels leave the chat usable, while a
    /// `Form` or a modal page does not.
    fn blocking_overlay(&self) -> bool {
        if self.camera_modal.is_some() {
            return true;
        }
        // During a decoding within the gallery, `overlay` is None but the veil
        // of the viewer already owns the window: composer, pasting and dragging
        // must stay blocked.
        if self.image_gallery.is_some() {
            return true;
        }
        self.overlay
            .as_ref()
            .is_some_and(|overlay| overlay.kind.blocks_chat())
    }

    fn can_manage(&self) -> bool {
        self.preferences
            .active_room
            .as_ref()
            .and_then(|id| self.details.get(id))
            .is_some_and(|details| details.moi >= details.niveau_etat)
    }
    fn persist(&self) {
        self.backend.save_preferences(&self.preferences);
    }

    /// A session opens for `user`: the settings of another account are emptied.
    /// The room and the voice "at startup" only hold for a resumed session
    /// (`connue`), not right after a sign-in.
    fn own_preferences(
        &mut self,
        user: &str,
        connue: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preferences.account.as_deref().is_some_and(|account| account != user) {
            self.forget_account_preferences(window, cx);
        }
        if !connue {
            self.startup_room_applied = true;
        }
        if self.preferences.account.is_none() {
            self.preferences.account = Some(user.to_owned());
            self.persist();
        }
    }

    fn forget_account_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences.forget_account();
        self.thread_panel = Default::default();
        self.reply = None;
        self.edit = None;
        self.composer.update(cx, |input, cx| input.set_value("", window, cx));
        self.backend
            .dispatch(Action::Shortcuts(Box::new(self.preferences.clone())));
        self.sync_voice_settings();
        self.persist();
    }
    fn refresh_list(&mut self) {
        self.chat_rows = self.chat_groups(self.active_messages());
        #[cfg(debug_assertions)]
        self.trace_chat_rows();
        self.list.reset(self.chat_rows.len() + self.active_pending_rows().count());
    }

    /// Loads the history of the open room as long as its timeline is too short
    /// to scroll (see `wants_history`): at each received timeline and after
    /// each loaded page, until the view is filled or the start is reached.
    fn fill_history(&mut self, room: &str) {
        if self.preview_mode
            || self.history_loading.is_some()
            || self.history_failed.as_deref() == Some(room)
            || self.preferences.active_room.as_deref() != Some(room)
            || !wants_history(self.timelines.get(room))
        {
            return;
        }
        let oldest = oldest_message(self.timelines.get(room));
        if !history_fill_progressed(self.history_fill_from.as_ref(), room, &oldest) {
            return;
        }
        self.history_fill_from = Some((room.to_owned(), oldest));
        self.history_loading = Some(room.to_owned());
        self.backend.dispatch(Action::More(room.to_owned()));
    }

    /// Waiting messages that have their own line at the bottom of the timeline:
    /// the new messages of the open room. A waiting edit shows on the message
    /// it changes.
    fn active_pending_rows(&self) -> impl Iterator<Item = &PendingMessage> {
        let room = self.preferences.active_room.as_deref();
        // Separate threads: a sending in a thread shows in its thread.
        let separate = self.threads_separate();
        self.pending.iter().filter(move |p| {
            Some(p.room.as_str()) == room && p.edit.is_none() && !(separate && p.thread.is_some())
        })
    }
    fn next_request(&mut self) -> u64 {
        self.requests += 1;
        self.requests
    }

    fn select_room(&mut self, room: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.active_room.as_deref() != Some(room.as_str()) {
            self.cancel_chat_video();
            if matches!(self.overlay.as_ref().map(|o| &o.kind), Some(OverlayKind::ChatVideo)) { self.overlay = None; }
            self.cancel_message_preview();
            if matches!(
                self.overlay.as_ref().map(|o| &o.kind),
                Some(OverlayKind::MessagePreview(_))
            ) {
                self.overlay = None;
            }
            if matches!(
                self.previous_overlay.as_ref().map(|o| &o.kind),
                Some(OverlayKind::MessagePreview(_))
            ) {
                self.previous_overlay = None;
            }
            self.pin_ui.highlight = None;
        }
        if self.image_gallery.as_ref().is_some_and(|g| g.room != room) {
            self.image_gallery = None;
            if let Some(request) = self.opening_media.take() {
                self.backend.dispatch(Action::CancelMedia(request));
            }
            self.stop_player(window);
            self.overlay = None;
        }
        if self.inline.as_ref().is_some_and(|p| p.room != room) {
            self.stop_inline(window);
        }
        if self.preferences.active_room.as_ref() != Some(&room) {
            // Coming back to a room gives the history another chance.
            self.history_failed = None;
            self.history_fill_from = None;
        }
        let needs_history = if self.preview_mode {
            self.timelines
                .get(&room)
                .is_none_or(|timeline| timeline.messages.is_empty() && timeline.a_plus)
        } else {
            self.history_failed.as_ref() != Some(&room) && wants_history(self.timelines.get(&room))
        };
        if self.preferences.active_room.as_ref() == Some(&room)
            && (self.details.contains_key(&room) || self.selecting_rooms.contains(&room))
            && (!needs_history || self.history_loading.as_ref() == Some(&room))
        {
            return;
        }
        // The text in progress stays where it was written (room or thread); an
        // open thread closes, the new room opens on its messages.
        self.stash_composer(cx);
        self.thread_panel.open = None;
        self.thread_panel.room_seen = None;
        self.thread_panel.menu = false;
        self.emoji_picker = None;
        // A message menu anchored to another conversation does not survive a
        // change of room: its target is gone from the screen.
        if self.message_menu.take().is_some() {
            self.after_message_menu_closed();
        }
        self.drop_paths = false;
        self.poll_deadlines.clear();
        self.preferences.active_room = Some(room.clone());
        self.mark_room_read(&room);
        self.history_loading = None;
        self.reply = None;
        self.edit = None;
        self.pin_ui.composer_target = None;
        let draft = self
            .preferences
            .drafts
            .get(&room)
            .cloned()
            .unwrap_or_default();
        let placeholder = self
            .rooms
            .iter()
            .find(|r| r.id == room)
            .map(|r| t_args("chat.placeholder", &[("channel", r.name.clone())]))
            .unwrap_or_else(|| "Message".into());
        self.composer.update(cx, |input, cx| {
            input.set_value(draft, window, cx);
            input.set_placeholder(placeholder, window, cx);
        });
        self.chat_rows = self.chat_groups(self.active_messages());
        self.list = ListState::new(self.chat_rows.len(), ListAlignment::Bottom, px(600.));
        // New room: the view starts stuck to the bottom again, the arrow has
        // nothing to report and the red dot of the previous room does not
        // follow.
        self.chat_new_below = false;
        if self.selecting_rooms.insert(room.clone()) {
            self.backend.dispatch(Action::Select(room.clone()));
        }
        if needs_history {
            let oldest = oldest_message(self.timelines.get(&room));
            self.history_fill_from = Some((room.clone(), oldest));
            self.history_loading = Some(room.clone());
            self.backend.dispatch(Action::More(room));
        }
        self.update_board();
        self.persist();
    }

    fn update_board(&mut self) {
        let room = self.active_room();
        let space = self
            .preferences
            .active_space
            .as_ref()
            .and_then(|id| self.rooms.iter().find(|r| &r.id == id));
        let board = space
            .and_then(|s| s.board_room_id.clone())
            .or_else(|| room.and_then(|r| r.board_room_id.clone()));
        if self.board_scope.as_ref() != Some(&board) {
            self.board_scope = Some(board.clone());
            self.board = board;
            self.board_room = None;
            self.sounds.clear();
            self.memes.clear();
            self.board_can_upload = false;
            // The board changed: the Voice form of the old board is closed and
            // its generation cancelled before any new request.
            let fermeture = self.voice_panel_invalider(false);
            self.voice_panel_fermeture(fermeture);
            self.backend.dispatch(Action::Query {
                id: 0,
                kind: Query::Boards,
                room: self.board.clone().unwrap_or_default(),
                term: String::new(),
            });
        }
    }

    /// Reads the displayed board again 400 ms later: a burst of changes
    /// (several additions, a deletion and its redaction) only costs one
    /// reading.
    fn schedule_board_reload(&mut self, cx: &mut Context<Self>) {
        if self.board_reload_pending {
            return;
        }
        self.board_reload_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, _| {
                this.board_reload_pending = false;
                this.backend.dispatch(Action::Query {
                    id: 0,
                    kind: Query::Boards,
                    room: this.board.clone().unwrap_or_default(),
                    term: String::new(),
                });
            });
        })
        .detach();
    }

    fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .label(label)
            .small()
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
    }
    fn icon_button(
        &self,
        id: impl Into<ElementId>,
        icon: IconName,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .icon(icon)
            .ghost()
            .small()
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
    }
    fn caption(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_xs()
            .text_color(self.palette.muted)
            .child(text.into())
    }
    fn heading(&self, text: impl Into<SharedString>) -> Div {
        div()
            .font_family("Sion Heading")
            .text_size(px(13.))
            .font_weight(FontWeight::BOLD)
            .child(text.into())
    }

    /// Opens Settings → Audio and brings the transcription card into view. The
    /// scroll is computed after the frame that has just measured the page: the
    /// bounds of the card and those of the "settings" scrolling area are then
    /// up to date, without a hard-coded offset.
    pub(super) fn open_transcription_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_page(Page::Audio, window, cx);
        let owner = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = owner.update(cx, |this, cx| {
                let Some(card) = this
                    .module_bounds
                    .borrow()
                    .get("settings-transcription-card")
                    .copied()
                else {
                    return;
                };
                let handle = this.scroll_handle("settings");
                let viewport = handle.bounds();
                if card.size.height <= px(1.) || viewport.size.height <= px(1.) {
                    return;
                }
                let offset = handle.offset();
                let bottom = -handle.max_offset().y;
                let y = (offset.y + viewport.origin.y - card.origin.y - px(8.))
                    .clamp(bottom, px(0.));
                if y != offset.y {
                    handle.set_offset(point(offset.x, y));
                    cx.notify();
                }
            });
        });
    }

    fn act(&mut self, action: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.login_action(&action, window, cx) {
            return;
        }
        // The private checks have no session: the vote and the closing are
        // logged then short-circuited, like the form sendings.
        #[cfg(debug_assertions)]
        if self.preview_mode
            && let UiAction::Mutate(
                kind @ (Mutation::Poll | Mutation::Vote | Mutation::EndPoll),
                target,
                payload,
            ) = &action
            {
                let kind = match kind {
                    Mutation::Poll => "poll",
                    Mutation::Vote => "vote",
                    _ => "end",
                };
                let _ = std::fs::write(
                    self.backend.directory.join("preview-poll-action.json"),
                    json!({"kind": kind, "event": target, "payload": payload}).to_string(),
                );
                self.overlay = None;
                cx.notify();
                return;
            }
        match action {
            UiAction::AdminSection(section) => self.open_admin_section(section, window, cx),
            UiAction::AdminAccountFilter(filter) => {
                self.admin.account_filter = filter;
                cx.notify();
            }
            UiAction::AdminOpenRoom(room) => {
                self.close_admin();
                self.act(UiAction::Room(room), window, cx);
            }
            UiAction::AdminTokenForm => self.open_token_form(window, cx),
            UiAction::AdminTokenSubmit => self.submit_token_form(cx),
            UiAction::AdminInvite => self.toggle_invite(window, cx),
            UiAction::AdminInviteDuration(duration) => self.set_invite_duration(duration, cx),
            UiAction::AdminInviteCreate => self.create_invite(window, cx),
            UiAction::AdminInviteCopy => self.copy_invite(admin_menu::InviteSlot::Admin, cx),
            UiAction::AdminInviteMail => self.mail_invite(admin_menu::InviteSlot::Admin, cx),
            UiAction::AdminInviteNew => self.new_invite(window, cx),
            UiAction::AdminAsksRefresh => {
                self.asks_read();
                cx.notify();
            }
            UiAction::AdminAskLink(request) => self.ask_link(request, cx),
            UiAction::AdminAskRefuse(request) => self.ask_refuse(request, window, cx),
            UiAction::AdminAskRefuseCancel => self.ask_refuse_cancel(cx),
            UiAction::AdminAskRefuseConfirm => self.ask_refuse_confirm(cx),
            UiAction::SpaceInviteCreate => self.space_invite_create(window, cx),
            UiAction::SpaceInviteCopy => self.copy_invite(admin_menu::InviteSlot::Space, cx),
            UiAction::SpaceInviteMail => self.mail_invite(admin_menu::InviteSlot::Space, cx),
            UiAction::SpaceInviteAgain => self.space_invite_again(window, cx),
            UiAction::SpaceAskSend => self.ask_send(cx),
            UiAction::SpaceAskCopy => self.ask_copy(cx),
            UiAction::SpaceAskMail => self.ask_mail(cx),
            UiAction::SpaceAskAgain => self.ask_again(cx),
            UiAction::AdminApproveSpace(space) => self.admission_toggle_space(space, cx),
            UiAction::AdmissionUnfold(space) => self.admission_unfold(space, window, cx),
            UiAction::AdmissionRoom(room) => self.admission_toggle_room(room, cx),
            UiAction::AdmissionAll(space, on) => self.admission_mark(space, on, cx),
            UiAction::AdminForm(k, target) => self.open_admin_form(k, target, window, cx),
            UiAction::AdminRefresh => self.admin_refresh(),
            UiAction::AdminRoomFilter(k) => self.admin_set_filter(k),
            UiAction::AdminRoomReview(room) => self.admin_review_room(room),
            UiAction::AdminDeleteRoom(room) => self.confirm_admin_room(room),
            UiAction::AdminManageSpace(room) => {
                self.close_admin();
                self.act(UiAction::Space(Some(room.clone())), window, cx);
                self.open_space_dialog(room, spaces::SpaceTab::General, window, cx);
            }
            UiAction::AdminChoice(k, v) => {
                if let Some(o) = &mut self.overlay
                    && o.request.is_none() {
                        o.flags.insert(k, v);
                    }
            }
            UiAction::InlinePlay {
                room,
                event,
                attachment,
                url,
                name,
                audio,
            } => self.open_inline(room, event, attachment, url, name, audio, window, cx),
            UiAction::InlinePause => self.pause_inline(),
            UiAction::InlineClose => {
                self.stop_inline(window);
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            UiAction::InlineFullscreen => self.fullscreen_inline(window),
            UiAction::InlineMute => self.mute_inline(),
            UiAction::InlineVolume(gain) => self.volume_inline(gain),
            UiAction::InlineSeek(position) => self.seek_inline(position),
            UiAction::ReviewModelDelete(kind, model) => {
                self.review_model_delete(kind, model, window, cx)
            }
            UiAction::ConfirmModelDelete => self.confirm_model_delete(window, cx),
            UiAction::CancelModelDelete => {
                if let Some(o) = &mut self.overlay {
                    o.data["model_delete"] = Value::Null;
                }
            }
            UiAction::ToggleAdmin => {
                if self.server_admin() {
                    if self.admin.open {
                        self.close_admin();
                    } else {
                        self.open_admin(window, cx);
                    }
                }
            }
            UiAction::SaveAccountName => {
                if self.name_saving {
                    return;
                }
                let name = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == "name"))
                    .map(|f| f.input.value(cx).to_string())
                    .unwrap_or_default();
                if !name.trim().is_empty() && self.profile_name.as_deref() != Some(name.as_str()) {
                    if self.preview_mode {
                        self.profile_name = Some(name);
                        self.account_notice = Some((true, t("settings.profileSaved").to_owned()));
                        self.preview_settings_action("account-name", "");
                    } else {
                        self.name_saving = true;
                        self.account_notice = None;
                        self.act(
                            UiAction::Mutate(
                                Mutation::ProfileName,
                                String::new(),
                                json!({"name":name}),
                            ),
                            window,
                            cx,
                        );
                    }
                }
            }
            UiAction::ProfileBanner(clear) => {
                if self.banner_uploading || self.crop.is_some() {
                    return;
                }
                self.account_notice = None;
                if self.preview_mode {
                    self.preview_settings_action(
                        "account-banner",
                        if clear { "remove" } else { "pick" },
                    );
                    // The preview has no file picker: the 3:1 editor opens on a
                    // deterministic picture (harness).
                    #[cfg(debug_assertions)]
                    if !clear {
                        self.open_crop(
                            crate::image_crop::Target::Banner,
                            crate::image_crop::fixture(1800, 1200),
                            window,
                            cx,
                        );
                        return;
                    }
                    self.banner_uploading = true;
                } else {
                    // Busy during the picker (no second picker), then during
                    // the upload after the crop.
                    self.banner_uploading = true;
                    self.backend.dispatch(Action::ProfileBanner(clear));
                }
            }
            UiAction::Noop => {}
            UiAction::Language(language) => {
                self.preferences.language = language.into();
                self.persist();
                self.refresh_language(window, cx);
            }
            UiAction::SettingValue(key, value) => self.setting_value(key, value, window, cx),
            UiAction::SettingNumber(key, value) => self.setting_number(key, value),
            UiAction::SelectTheme(id) => self.select_theme(&id, window, cx),
            UiAction::RemoveTheme(id) => {
                self.preferences
                    .custom_themes
                    .retain(|theme| theme.id != id);
                if self.preferences.theme_id == id {
                    self.select_theme("sion-dark", window, cx);
                } else {
                    self.persist();
                }
            }
            UiAction::CopyTheme => {
                cx.write_to_clipboard(ClipboardItem::new_string(serde_json::to_string_pretty(&json!({"format":1,"name":"Sion","mode":if self.preferences.dark{"dark"}else{"light"},"tokens":theme::tokens(&self.preferences)})).unwrap_or_default()));
                self.notice = Some((t("settings.themeCopied").into(), Instant::now()));
            }
            UiAction::CueSource(key) => {
                if self.preview_mode {
                    self.preview_settings_action("cue-source", key);
                } else {
                    self.backend.dispatch(Action::CueSource(key.into()));
                }
            }
            UiAction::CueReset(key) => {
                self.preferences.voice_sounds.remove(key);
                self.persist();
                self.sync_voice_settings();
            }
            UiAction::CuePreview(key) => {
                if self.preview_mode {
                    self.preview_settings_action("cue-preview", key);
                } else {
                    self.backend.dispatch(Action::CuePreview(key.into()));
                }
            }
            UiAction::AudioTestSpeaker => {
                if self.preview_mode {
                    self.preview_settings_action("speaker", "");
                } else {
                    self.backend.dispatch(Action::AudioTestSpeaker);
                }
            }
            UiAction::MemberMenu(action) => self.member_menu_action(action, window, cx),
            UiAction::RecordShortcut(kind) => {
                self.board_shortcut_capture = None;
                self.recording_shortcut = Some(kind);
                self.focus.focus(window, cx);
            }
            UiAction::ClearShortcut(kind) => {
                match kind {
                    "toggle-sound" => self.preferences.soundboard_shortcut.clear(),
                    "toggle-meme" => self.preferences.memeboard_shortcut.clear(),
                    _ => return,
                }
                self.recording_shortcut = None;
                self.apply_shortcuts();
            }
            UiAction::BoardShortcutOpen(meme, id) => {
                self.open_board_shortcut(meme, id, window, cx);
            }
            UiAction::BoardShortcutClear(meme, id) => {
                self.clear_board_shortcut(meme, &id);
                if self
                    .board_shortcut_capture
                    .as_ref()
                    .is_some_and(|capture| capture.meme == meme && capture.id == id)
                {
                    self.board_shortcut_capture = None;
                }
            }
            UiAction::BoardShortcutRetry => {
                if let Some(capture) = self.board_shortcut_capture.as_mut() {
                    capture.key = None;
                    capture.issue = None;
                }
                self.focus.focus(window, cx);
            }
            UiAction::BoardShortcutSave => self.save_board_shortcut(),
            UiAction::BoardShortcutCancel => self.board_shortcut_capture = None,
            UiAction::ThemeFile(export) => {
                self.backend.dispatch(Action::ThemeFile(if export {Some(json!({"format":1,"name":"Sion","id":self.preferences.theme_id,"mode":if self.preferences.dark{"dark"}else{"light"},"tokens":theme::tokens(&self.preferences)}))}else{None}));
            }
            UiAction::BackgroundPick(scope) => {
                self.backend.dispatch(Action::PickPanelBackground(scope))
            }
            UiAction::BackgroundOption(scope, option, value) => {
                if option == "clear" {
                    self.preferences.layout.backgrounds.remove(&scope);
                } else if let Some(config) = self.preferences.layout.backgrounds.get_mut(&scope) {
                    match option {
                        "mode" => config.mode = value,
                        "anchor" => config.anchor = value,
                        "opacity" => {
                            if let Ok(value) = value.parse::<f32>() {
                                config.opacity = value.clamp(0., 1.);
                            }
                        }
                        _ => {}
                    }
                }
                self.persist();
            }
            UiAction::ImportMode(mode) => self.set_import_mode(mode, window, cx),
            UiAction::ImportListen => self.listen_import(window, cx),
            UiAction::ImportPublish => self.send_board_import(window, cx),
            UiAction::ImportTrimPlay => self.import_trim_toggle_play(window, cx),
            UiAction::ImportTrimZoom(step) => self.import_trim_zoom(step, cx),
            UiAction::ImportTrimNudge(tenths) => self.import_trim_nudge(tenths, window, cx),
            UiAction::ImportTrimSnap => self.import_trim_toggle_snap(cx),
            UiAction::ImportTrimLock => self.import_trim_toggle_lock(cx),
            UiAction::ImportTrimFixStart => self.import_trim_fix_start(window, cx),
            UiAction::ImportTrimFixEnd => self.import_trim_fix_end(window, cx),
            UiAction::ImportTrimTest => self.import_trim_test(window, cx),
            UiAction::ImportUrlInstall => {
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.preview_import_install(window, cx);
                    return;
                }
                self.import_url_install(cx);
            }
            UiAction::ImportUrlDownload => self.import_url_download(cx),
            UiAction::ImportUrlBrowser(browser) => self.import_url_browser(browser, cx),
            UiAction::ImportUrlBrowserAdvanced => self.import_url_browser_advanced(),
            UiAction::ImportUrlUpdateYtdlp => self.import_url_update_ytdlp(cx),
            UiAction::ImportUrlQuality(height) => {
                let mut draft = self.import_draft();
                draft.height = Some(height);
                self.store_import_draft(&draft);
                cx.notify();
            }
            UiAction::ImportUrlBack => self.import_url_back(window, cx),
            UiAction::ImportStage(stage) => {
                self.dispatch_import_stage(stage, None, window, cx);
            }
            UiAction::NotificationMode(mode) => {
                self.preferences.notification_mode = mode;
                self.persist();
            }
            #[cfg(debug_assertions)]
            UiAction::Popout(key) => {
                self.backend.voice.net.lock_or_recover().insert(key.clone());
                let frame = self.stream_frame(&key);
                let suspended = self.stream_suspended(&key);
                if let Some(handle) = self.popouts.get(&key)
                    && handle
                        .update(cx, |_, window, _| window.activate_window())
                        .is_ok()
                    {
                        return;
                    }
                let bounds = Bounds::centered(None, size(px(800.), px(450.)), cx);
                match cx.open_window(
                    WindowOptions {
                        titlebar: Some(TitlebarOptions {
                            title: Some(t("gpui.ui.sion_detached_video").into()),
                            ..Default::default()
                        }),
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        app_id: Some("com.sion.gpui".into()),
                        ..Default::default()
                    },
                    |_, cx| {
                        cx.new(|_| {
                            popout::VideoPopout::new(vec![popout::PopoutTile {
                                key: key.clone(),
                                name: self.share_name(&key),
                                frame,
                                suspended,
                                bounds: Default::default(),
                            }])
                        })
                    },
                ) {
                    Ok(handle) => {
                        self.popouts.insert(key, handle);
                        self.sync_video_view();
                    }
                    Err(error) => self.set_error(error.to_string()),
                }
                cx.notify();
            }
            UiAction::CloseSpaceDialog => {
                self.close_space_dialog();
                cx.notify();
            }
            UiAction::AddSpace => self.open_add_space(window, cx),
            UiAction::AddSpaceTab(create) => self.add_space_tab(create, window, cx),
            UiAction::AddSpaceFlag(cle) => {
                self.add_space_flag(cle);
                cx.notify();
            }
            UiAction::AddSpaceRoom(salon) => {
                self.add_space_room(salon);
                cx.notify();
            }
            UiAction::AddSpaceLogo => self.add_space_pick_logo(window, cx),
            UiAction::AddSpaceSubmit => self.submit_add_space(window, cx),
            UiAction::JoinSelected => {
                if self.space_join_pending {
                    return;
                }
                let Some(space) = self.space_browse.clone() else {
                    return;
                };
                let rejoints: HashSet<String> = self
                    .rooms
                    .iter()
                    .filter(|room| room.membership != "invite")
                    .map(|room| room.id.clone())
                    .chain(self.space_joined_rooms.iter().cloned())
                    .collect();
                let requests = desktop::selected_join_requests(
                    self.space_rooms.as_ref().map(|(_, valeur)| valeur),
                    &space,
                    &rejoints,
                    &self.space_selection,
                );
                if requests.is_empty() {
                    return;
                }
                let rooms = requests
                    .iter()
                    .map(|demande| {
                        json!({
                            "room": demande.room,
                            "name": demande.name,
                            "via": demande.via,
                        })
                    })
                    .collect::<Vec<_>>();
                let fields = json!({ "rooms": rooms });
                self.space_join_error = None;
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    // Preview: the complete payload (`via` servers included) is
                    // written for the harness, then the window closes as after
                    // a successful joining.
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-choose-join.json"),
                        json!({ "space": space, "rooms": fields["rooms"].clone() }).to_string(),
                    );
                    self.space_selection.clear();
                    self.space_browse = None;
                    self.space_rooms = None;
                    cx.notify();
                    return;
                }
                let id = self.next_request();
                self.space_join_request = Some(id);
                self.space_join_pending = true;
                self.backend.dispatch(Action::Mutate {
                    id,
                    kind: Mutation::JoinSelection,
                    room: space,
                    target: String::new(),
                    fields,
                });
                cx.notify();
            }
            UiAction::SpaceDialog(espace, onglet) => {
                self.open_space_dialog(espace, spaces::SpaceTab::parse(&onglet), window, cx);
            }
            UiAction::SpaceNewcomer(espace) => {
                self.open_space_dialog(espace, spaces::SpaceTab::Members, window, cx);
                if let Some(dialog) = &mut self.space_dialog {
                    dialog.newcomer_first = true;
                }
            }
            UiAction::SpaceBrowse(espace) => {
                self.open_space_browse(espace);
                cx.notify();
            }
            UiAction::SpaceRoomFlag(cle) => {
                if let Some(dialog) = &mut self.space_dialog {
                    match cle {
                        "voice" => dialog.room_voice = !dialog.room_voice,
                        "common" => dialog.room_common = !dialog.room_common,
                        "encrypted" => dialog.room_encrypted = !dialog.room_encrypted,
                        _ => {}
                    }
                }
                cx.notify();
            }
            UiAction::SpaceLeaveMode(avec) => {
                if let Some(dialog) = &mut self.space_dialog {
                    dialog.leave_with_rooms = avec;
                }
                cx.notify();
            }
            UiAction::SpaceConservationUnlimited => {
                if let Some(dialog) = &mut self.space_dialog {
                    dialog.conservation_unlimited = !dialog.conservation_unlimited;
                }
                cx.notify();
            }
            UiAction::SpaceLibraryBan => {
                if let Some(dialog) = &mut self.space_dialog {
                    dialog.library_ban = !dialog.library_ban;
                }
                cx.notify();
            }
            UiAction::CopyInvite(space) => {
                let lien = self.space_invite_link(&space);
                cx.write_to_clipboard(ClipboardItem::new_string(lien.clone()));
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-space-action.json"),
                        json!({ "action": "copy", "link": lien }).to_string(),
                    );
                }
                self.notice = Some((t("spaces.copied").into(), Instant::now()));
                log::info!("[Sion GPUI] invitation copiée : {lien}");
                cx.notify();
            }
            UiAction::RoomDialog(room, onglet) => {
                let tab = room_settings::RoomTab::parse(&onglet);
                self.open_room_dialog(room, tab, window, cx);
            }
            UiAction::RoomLeavePrompt(room) => {
                self.open_room_dialog(room, room_settings::RoomTab::Advanced, window, cx);
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.confirm_leave = true;
                }
                cx.notify();
            }
            UiAction::MarkRoomRead(room) => {
                self.mark_room_read(&room);
                #[cfg(debug_assertions)]
                if self.preview_mode
                    && let Ok(mut file) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(self.backend.directory.join("preview-room-actions.jsonl"))
                    {
                        use std::io::Write as _;
                        let _ =
                            writeln!(file, "{}", json!({ "action": "mark-read", "room": room }));
                    }
                cx.notify();
            }
            UiAction::RoomCopyLink(link) => {
                cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    // Read back through the same platform: the checker sees
                    // that the write did reach the clipboard, not only that the
                    // action was built.
                    let clipboard = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text())
                        .unwrap_or_default();
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-room-action.json"),
                        json!({ "action": "copy", "link": link, "clipboard": clipboard })
                            .to_string(),
                    );
                }
                self.notice = Some((t("spaces.copied").into(), Instant::now()));
                log::info!("[Sion GPUI] lien de salon copié : {link}");
                cx.notify();
            }
            UiAction::RoomAccessChoice(rule) => {
                let Some((room, _moi, rights)) = self.room_current_rights() else {
                    return;
                };
                if !rights.access {
                    self.room_status(t("gpui.roomReadOnly").to_owned(), true);
                    cx.notify();
                    return;
                }
                let allow = if matches!(rule, "restricted" | "knock_restricted") {
                    match self.room_parent_space(&room) {
                        Some(space) => vec![space],
                        None => {
                            self.room_status(t("gpui.roomNoSpace").to_owned(), true);
                            cx.notify();
                            return;
                        }
                    }
                } else {
                    Vec::new()
                };
                let control = format!("roomdlg-join-{rule}");
                self.room_mutate(
                    Mutation::RoomJoinRule,
                    String::new(),
                    json!({ "rule": rule, "allow": allow }),
                    &control,
                    window,
                    cx,
                );
            }
            UiAction::RoomHistoryChoice(value) => {
                let Some((_room, _moi, rights)) = self.room_current_rights() else {
                    return;
                };
                if !rights.history {
                    self.room_status(t("gpui.roomReadOnly").to_owned(), true);
                    cx.notify();
                    return;
                }
                let control = format!("roomdlg-history-{value}");
                self.room_mutate(
                    Mutation::RoomHistory,
                    String::new(),
                    json!({ "value": value }),
                    &control,
                    window,
                    cx,
                );
            }
            UiAction::RoomThreshold(key, level) => {
                let Some((_room, _moi, rights)) = self.room_current_rights() else {
                    return;
                };
                if !rights.roles {
                    self.room_status(t("gpui.roomReadOnly").to_owned(), true);
                    cx.notify();
                    return;
                }
                let control = format!("roomdlg-threshold-{key}-{level}");
                self.room_mutate(
                    Mutation::RoomPowerLevels,
                    String::new(),
                    json!({ "key": key, "level": level }),
                    &control,
                    window,
                    cx,
                );
            }
            UiAction::RoomMemberRole(user, level) => {
                let Some((_room, moi, rights)) = self.room_current_rights() else {
                    return;
                };
                if !rights.roles {
                    self.room_status(t("gpui.roomReadOnly").to_owned(), true);
                    cx.notify();
                    return;
                }
                let current = self.room_member_level(&user).unwrap_or_default();
                let me = self.user_id().to_owned();
                if let Err(key) = room_settings::level_guard(moi, current, level, user == me) {
                    self.room_status(t(key).to_owned(), true);
                    cx.notify();
                    return;
                }
                let index = self.room_member_index(&user).unwrap_or_default();
                self.room_mutate(
                    Mutation::RoomPowerLevels,
                    user,
                    json!({ "level": level }),
                    &format!("roomdlg-role-{index}-{level}"),
                    window,
                    cx,
                );
            }
            UiAction::RoomConservationUnlimited => {
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.conservation_unlimited = !dialog.conservation_unlimited;
                }
                cx.notify();
            }
            UiAction::RoomLeaveConfirm(open) => {
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.confirm_leave = open;
                }
                cx.notify();
            }
            UiAction::RoomEncryptionPrompt(open) => {
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.encryption_prompt = open;
                }
                cx.notify();
            }
            UiAction::RoomEncryptionConfirm => {
                let Some((_room, _moi, rights)) = self.room_current_rights() else {
                    return;
                };
                if !rights.encryption {
                    self.room_status(t("gpui.roomReadOnly").to_owned(), true);
                    cx.notify();
                    return;
                }
                self.room_mutate(
                    Mutation::RoomEncryption,
                    String::new(),
                    json!({ "confirmed": true }),
                    "roomdlg-encryption-confirm",
                    window,
                    cx,
                );
            }
            UiAction::RoomAliasRemove => {
                let Some((_room, _moi, rights)) = self.room_current_rights() else {
                    return;
                };
                if !rights.alias {
                    self.room_status(t("gpui.roomReadOnly").to_owned(), true);
                    cx.notify();
                    return;
                }
                self.room_mutate(
                    Mutation::RoomAlias,
                    String::new(),
                    json!({ "alias": "" }),
                    "roomdlg-alias-remove",
                    window,
                    cx,
                );
            }
            UiAction::CleanDms => self.open_clean_dms(cx),
            UiAction::CleanDmsConfirm => self.confirm_clean_dms(window, cx),
            UiAction::CleanDmsCancel => {
                self.clean_dms = None;
                self.clean_dms_request = None;
                self.forget_preview_bounds("clean-dms");
                cx.notify();
            }
            UiAction::ShareFloat => {
                self.preferences.layout.share_floating = true;
                self.persist();
                cx.notify();
            }
            UiAction::ShareStep(pas) => {
                // Same shares as the tabs: those in a window are not among them.
                let total = self.share_keys().len();
                if total > 0 {
                    let courant = self.share_index.min(total - 1) as i32;
                    self.share_index = ((courant + pas).rem_euclid(total as i32)) as usize;
                    self.sync_video_view();
                    cx.notify();
                }
            }
            UiAction::SetShareMute(key, muted) => self.set_share_mute(&key, muted, cx),
            UiAction::SetShareVolume(key, volume) => {
                self.preferences
                    .share_volumes
                    .entry(key)
                    .or_default()
                    .volume = volume.clamp(0., 2.);
                self.persist();
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::ParticipantVolumes(
                        self.preferences.clone(),
                    ));
                cx.notify();
            }
            UiAction::HideShare(key) => {
                // Hiding really cuts the stream (the SFU stops sending it), not
                // only the display.
                let visible = self.hidden_shares.remove(&key);
                if !visible {
                    self.hidden_shares.insert(key.clone());
                }
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::ShareVideoVisible(key, visible));
                self.sync_video_view();
                cx.notify();
            }
            UiAction::ShareFullscreen(key) => {
                let open = self.fullscreen_share.as_deref() != Some(key.as_str());
                let mut net = self.backend.voice.net.lock_or_recover();
                if open {
                    net.insert(key.clone());
                } else {
                    net.remove(&key);
                }
                drop(net);
                self.fullscreen_share = open.then_some(key);
                // Full screen of the system, not only of the window: the share
                // takes the whole screen, taskbar included.
                window.toggle_fullscreen();
                self.sync_video_view();
                cx.notify();
            }
            UiAction::Pip(key) => self.act(UiAction::PipMany(vec![key]), window, cx),
            UiAction::PipMany(keys) => {
                let focus = popout::default_focus(keys.iter());
                self.act(UiAction::PipManyFocus { keys, focus }, window, cx);
            }
            UiAction::PipManyFocus { keys, focus } => {
                // Detaching an enlarged camera closes the enlargement,
                // otherwise the same camera would stay painted large behind the
                // PiP.
                if self
                    .camera_expanded
                    .as_deref()
                    .is_some_and(|key| keys.iter().any(|wanted| wanted == key))
                {
                    self.camera_expanded = None;
                }
                let tiles: Vec<popout::PopoutTile> = keys
                    .iter()
                    .map(|key| popout::PopoutTile {
                        key: key.clone(),
                        name: self.share_name(key),
                        frame: self.stream_frame(key),
                        suspended: self.stream_suspended(key),
                        bounds: Default::default(),
                    })
                    .collect();
                if tiles.is_empty() {
                    return;
                }
                // A window already exists for one of the streams: the same
                // window is synchronised again (tiles, focus, routing by key).
                // An added stream is never dropped in favour of a simple "bring
                // to the front".
                if let Some(handle) = keys.iter().find_map(|key| self.pips.get(key)).copied()
                    && handle
                        .update(cx, |view, window, cx| {
                            view.sync_tiles(tiles.clone(), focus.clone(), window, cx);
                            window.activate_window();
                        })
                        .is_ok()
                    {
                        for key in &keys {
                            if let Some(other) = self.pips.get(key).copied()
                                && other != handle {
                                    let key = key.clone();
                                    let _ = other.update(cx, |view, window, cx| {
                                        if view.remove(&key, window, cx) {
                                            window.remove_window();
                                        }
                                    });
                                }
                            self.pips.insert(key.clone(), handle);
                        }
                        self.sync_video_view();
                        cx.notify();
                        return;
                    }
                // Small window above the rest: `WindowKind::PopUp` is the only
                // type that this GPUI puts in the foreground. A single tile
                // takes 480×270; several keep the side by side / 2×2 formats.
                let layout = self.preferences.layout.clone();
                let saved_size = layout.pip_size.and_then(|sz| {
                    (sz[0].is_finite()
                        && sz[1].is_finite()
                        && sz[0] >= 240.
                        && sz[1] >= 135.
                        && sz[0] <= 1920.
                        && sz[1] <= 1080.)
                        .then(|| size(px(sz[0]), px(sz[1])))
                });
                let normal_size = saved_size.unwrap_or(match tiles.len() {
                    1 => size(px(popout::PIP_NORMAL.0), px(popout::PIP_NORMAL.1)),
                    2 => size(px(760.), px(240.)),
                    _ => size(px(640.), px(400.)),
                });
                let large = layout.pip_large;
                let dimensions = if large {
                    size(px(popout::PIP_LARGE.0), px(popout::PIP_LARGE.1))
                } else {
                    normal_size
                };
                // Position restored then snapped to a corner (48 px threshold).
                // Under Wayland, the compositor may ignore it: nothing can be
                // done.
                let raw_origin = layout
                    .pip_origin
                    .map(|o| point(px(o[0]), px(o[1])))
                    .unwrap_or(point(px(48.), px(48.)));
                let origin = match cx.primary_display() {
                    Some(display) => {
                        popout::snap_to_corner(raw_origin, dimensions, display.bounds())
                    }
                    None => raw_origin,
                };
                // The PiP reads the sound from the preferences and publishes
                // the pointer through the voice engine, without `popout`
                // depending on it.
                let voice = self.backend.voice.clone();
                let publish: Arc<dyn Fn(String, String, f32, f32) + Send + Sync> = {
                    let voice = voice.clone();
                    Arc::new(move |target, name, x, y| {
                        voice.publish_pip_cursor(target, name, x, y)
                    })
                };
                let hide: Arc<dyn Fn(String) + Send + Sync> =
                    Arc::new(move |target| voice.publish_pip_cursor_hide(target));
                let app = cx.weak_entity();
                let main_window = window.window_handle();
                let cursor_name = self
                    .profile_name
                    .clone()
                    .unwrap_or_else(|| self.user_id().to_string());
                // Initial sound of the focused stream: a render cannot read the
                // application (the window opens while it is borrowed).
                let muted = focus
                    .clone()
                    .filter(|key| keys.iter().any(|wanted| wanted == key))
                    .or_else(|| popout::default_focus(keys.iter()))
                    .is_some_and(|key| self.share_audio(&key).0);
                match cx.open_window(
                    WindowOptions {
                        titlebar: Some(TitlebarOptions {
                            title: Some("Sion — incrustation".into()),
                            ..Default::default()
                        }),
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            origin, dimensions,
                        ))),
                        kind: WindowKind::PopUp,
                        is_resizable: true,
                        app_id: Some("com.sion.gpui".into()),
                        ..Default::default()
                    },
                    |_, cx| {
                        cx.new(|_| {
                            popout::VideoPopout::new_pip(
                                tiles,
                                focus,
                                app,
                                main_window,
                                popout::PipCursor { publish, hide },
                                cursor_name,
                                muted,
                                large,
                                normal_size,
                            )
                        })
                    },
                ) {
                    Ok(handle) => {
                        // A same window for each share of the grid: the
                        // pictures of each one are routed there by key.
                        for key in keys {
                            self.pips.insert(key, handle);
                        }
                        self.sync_video_view();
                    }
                    Err(error) => self.set_error(error.to_string()),
                }
            }
            UiAction::Room(room) => {
                self.close_admin();
                if self
                    .overlay
                    .as_ref()
                    .is_some_and(|o| matches!(o.kind, OverlayKind::Page(Page::Admin)))
                {
                    self.act(UiAction::Close, window, cx);
                }
                self.select_room(room, window, cx);
            }
            UiAction::ChannelRoom(room) => {
                if !self.expanded_voice_rooms.remove(&room) {
                    self.expanded_voice_rooms.insert(room.clone());
                }
                self.select_room(room, window, cx);
            }
            // A space on invitation has nothing to show before it is joined:
            // its invitation card, without leaving the current space.
            UiAction::Space(Some(space)) if self.invited_space(&space) => {
                self.open_space_dialog(space, spaces::SpaceTab::General, window, cx);
            }
            UiAction::Space(space) => {
                self.cancel_chat_video();
                if matches!(
                    self.overlay.as_ref().map(|o| &o.kind),
                    Some(OverlayKind::ChatVideo)
                ) {
                    self.overlay = None;
                }
                if self.preferences.active_space != space {
                    self.stop_inline(window);
                }
                if self.preferences.active_space.as_deref() != Some("@dm") {
                    self.last_space = self.preferences.active_space.clone();
                }
                self.preferences.active_space = space;
                self.sync_admin_scope();
                self.member_request = None;
                self.member_search
                    .update(cx, |input, cx| input.set_value("", window, cx));
                if self.preferences.layout.sidebar_mode == crate::layout::SidebarMode::Hidden {
                    self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail;
                }
                self.update_board();
                self.persist();
            }
            UiAction::Sidebar => {
                self.hover_epoch += 1;
                self.hovered_voice = None;
                self.hover_closing = false;
                self.preferences.layout.cycle_sidebar();
                self.persist();
            }
            UiAction::SidebarReveal => {
                self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail;
                self.persist();
            }
            UiAction::LayoutOption(key, value) => {
                match key {
                    "sidebar-side" => self.preferences.layout.sidebar_side = value,
                    "sidebar-mode" => {
                        self.preferences.layout.sidebar_mode = match value.as_str() {
                            "rail" => crate::layout::SidebarMode::Rail,
                            "hidden" => crate::layout::SidebarMode::Hidden,
                            _ => crate::layout::SidebarMode::Full,
                        }
                    }
                    "navigation" => self.preferences.layout.navigation_position = value,
                    "share-dock" => self.preferences.layout.share_floating = value == "floating",
                    "share-mosaic" => {
                        self.preferences.layout.share_mosaic = value == "on";
                        self.persist();
                        self.sync_video_view();
                    }
                    "share-cursor" => {
                        let enabled = value == "on";
                        self.preferences.layout.share_cursor = enabled;
                        self.persist();
                        // Publication guard and targeted expiry when turned OFF,
                        // synchronous so that an immediate move does not leave.
                        self.backend.voice.set_share_cursor(enabled);
                    }
                    "share-height" => {
                        if let Ok(value) = value.parse::<f32>() {
                            self.preferences.layout.share_height_vh = value.clamp(8., 85.);
                        }
                    }
                    "reset-layout" => {
                        let backgrounds = std::mem::take(&mut self.preferences.layout.backgrounds);
                        self.preferences.layout = crate::layout::DesktopLayout::default();
                        self.preferences.layout.backgrounds = backgrounds;
                        self.preferences.panel_positions.clear();
                        // The default layout turns "shared mouse" on again: the
                        // guard of the engine must follow the preference.
                        self.backend
                            .voice
                            .set_share_cursor(self.preferences.layout.share_cursor);
                    }
                    "reset-zone" => {
                        self.preferences
                            .layout
                            .set_size(&value, crate::layout::default_size(&value));
                    }
                    "sidebar-width" => {
                        if let Ok(value) = value.parse::<f32>() {
                            self.preferences.layout.sidebar_width = value.clamp(200., 400.);
                            if self.preferences.layout.sidebar_mode
                                == crate::layout::SidebarMode::Rail
                            {
                                self.preferences.layout.sidebar_mode =
                                    crate::layout::SidebarMode::Full;
                            }
                        }
                    }
                    "reset-sidebar-width" => {
                        self.preferences.layout.sidebar_width = 260.;
                        self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Full;
                    }
                    key if key.starts_with("size-") => {
                        if let Ok(value) = value.parse::<f32>() {
                            self.preferences.layout.set_size(&key[5..], value);
                        }
                    }
                    "channel-sort" => self.preferences.channel_sort = value,
                    "threads-view" => {
                        self.preferences.threads_view = if value == "separate" {
                            value
                        } else {
                            "conversation".into()
                        };
                        // What was read in the room was read in its threads.
                        self.catch_up_thread_markers();
                        self.refresh_list();
                    }
                    "theme" => {
                        self.preferences.dark = value != "sion-light";
                        self.preferences.theme_id = value;
                        self.preferences.theme_tokens.clear();
                        Theme::change(
                            if self.preferences.dark {
                                ThemeMode::Dark
                            } else {
                                ThemeMode::Light
                            },
                            Some(window),
                            cx,
                        );
                        self.palette = Palette::new(&self.preferences);
                        component_theme(&self.preferences, cx);
                    }
                    "accent-default" => {
                        self.preferences.accent_custom = None;
                        self.palette = Palette::new(&self.preferences);
                        component_theme(&self.preferences, cx);
                    }
                    _ => {}
                }
                self.persist();
            }
            UiAction::Panel(panel) => {
                if self.preferences.panels.iter().any(|p| p == panel) {
                    self.preferences.panels.retain(|p| p != panel);
                    // The cross of the module held the focus: it goes back to
                    // the opener, or to the application when nothing was
                    // focused.
                    if self.panel_close_focused(panel, window) {
                        match self.disposition.return_focus.take() {
                            Some(handle) => handle.focus(window, cx),
                            None => self.focus.focus(window, cx),
                        }
                    }
                    self.disposition.pending_focus = None;
                } else {
                    self.preferences.panels.push(panel.into());
                    self.disposition.return_focus = window.focused(cx);
                    // The focus goes to the cross of the open module right now:
                    // waiting for its render would leave the cross of the
                    // previous module focused when two modules follow each
                    // other.
                    self.disposition.pending_focus = None;
                    let close = self.disposition_focus(&format!("close-{panel}"), cx);
                    close.focus(window, cx);
                }
                if panel == "transcription"
                    && !self
                        .preferences
                        .panels
                        .iter()
                        .any(|open| open == "transcription")
                {
                    // Closing the module gives the generation in flight up, but
                    // keeps the summaries already obtained: opening them again
                    // never runs the model again.
                    self.transcript_summary_panel_closed();
                }
                if panel == "soundboard" || panel == "memeboard" {
                    self.update_board();
                    // Module closed: no surface left for the Voice form, it is
                    // closed (a generation in flight is cancelled).
                    let soundboard_open = self
                        .preferences
                        .panels
                        .iter()
                        .any(|ouvert| ouvert == "soundboard");
                    if panel == "soundboard" && !soundboard_open {
                        let fermeture = self.voice_panel.fermer();
                        self.voice_panel_fermeture(fermeture);
                        self.voice_panel_purger_sondes();
                    } else {
                        let fermeture = self.voice_panel_invalider(self.board_can_upload);
                        self.voice_panel_fermeture(fermeture);
                    }
                    cx.notify();
                }
                if let Some(room) = &self.preferences.active_room {
                    if panel == "pins"
                        && !self.preview_mode {
                            self.backend.dispatch(Action::Pins(room.clone()));
                        }
                    if panel == "transcription" {
                        // The module follows the *connected* voice, not the
                        // active text room: a different room must never provide
                        // the corpus of the meeting. A request already in
                        // flight for this room is not doubled.
                        if let Some(voice_room) = self.transcript_voice_room()
                            && !self.preview_mode {
                                self.request_transcript_history(voice_room);
                            }
                    }
                }
                self.persist();
            }
            UiAction::MovePanel(panel, position) => {
                if panel == "espaces" {
                    self.preferences.layout.navigation_position = position;
                } else if matches!(position.as_str(), "before" | "after") {
                    let zone = self
                        .preferences
                        .panel_positions
                        .get(&panel)
                        .map(String::as_str)
                        .unwrap_or("right");
                    let neighbors: Vec<_> = self
                        .preferences
                        .panels
                        .iter()
                        .filter(|id| {
                            self.preferences
                                .panel_positions
                                .get(*id)
                                .map(String::as_str)
                                .unwrap_or("right")
                                == zone
                        })
                        .cloned()
                        .collect();
                    if let Some(index) = neighbors.iter().position(|id| id == &panel) {
                        let other = if position == "before" {
                            index.checked_sub(1)
                        } else {
                            Some(index + 1)
                        };
                        if let Some(other) = other.and_then(|index| neighbors.get(index)) {
                            let a = self
                                .preferences
                                .panels
                                .iter()
                                .position(|id| id == &panel)
                                .unwrap();
                            let b = self
                                .preferences
                                .panels
                                .iter()
                                .position(|id| id == other)
                                .unwrap();
                            self.preferences.panels.swap(a, b);
                        }
                    }
                } else {
                    crate::layout::place(
                        &mut self.preferences.panels,
                        &mut self.preferences.panel_positions,
                        &panel,
                        &position,
                        None,
                    );
                }
                self.persist();
            }
            UiAction::Page(page) => {
                // The list of the default room belongs to the General tab:
                // changing the page closes it, without leaving an orphan panel.
                self.default_channel_open = false;
                self.open_page(page, window, cx)
            }
            UiAction::Form(kind, target) => {
                if !self.browser_account_form(&kind, &target) {
                    self.open_form(kind, target, window, cx);
                }
                cx.notify();
            }
            UiAction::ShareOptions(editing) => {
                self.open_share_options(editing);
                // The popover of the ⋯ menu keeps the focus after its choice:
                // the window takes it back so that Escape and the shortcuts
                // work.
                self.focus.focus(window, cx);
                cx.notify();
            }
            UiAction::ShareOptionsAdvanced => {
                if let Some(options) = &mut self.share_options {
                    options.advanced_open = !options.advanced_open;
                }
                cx.notify();
            }
            UiAction::SettingsSection(section) => self.open_settings_section(section, window, cx),
            UiAction::BackgroundScope(scope) => {
                self.settings_background_scope = scope;
                cx.notify();
            }
            UiAction::DefaultChannelPicker => {
                self.default_channel_open = true;
                self.default_channel_search
                    .update(cx, |input, cx| input.set_value("", window, cx));
                cx.notify();
            }
            UiAction::ShareOptionsClose => {
                self.close_share_options();
                self.focus.focus(window, cx);
                cx.notify();
            }
            UiAction::ShareOptionsConfirm => self.confirm_share_options(window, cx),
            UiAction::ShareMonitor(index) => {
                self.preferences.share_source_index = u32::try_from(index).unwrap_or(0);
                self.persist();
                self.sync_share_preferences();
                cx.notify();
            }
            UiAction::Close => {
                self.default_channel_open = false;
                if self.crop.is_some() {
                    // The cropping editor comes before everything: Escape
                    // closes it before the surface that opened it.
                    self.crop_cancel(window, cx);
                    cx.notify();
                    return;
                }
                if self.inline.as_ref().is_some_and(|p| p.fullscreen) {
                    self.fullscreen_inline(window);
                    cx.notify();
                    return;
                }
                if self.space_dialog.is_some() {
                    self.close_space_dialog();
                    cx.notify();
                    return;
                }
                if self.add_space.is_some() {
                    if !self.add_space_busy() {
                        self.close_add_space(window, cx);
                    }
                    cx.notify();
                    return;
                }
                // The welcome assistant only closes through "Finish": Escape
                // must not give the focus to the composer hidden behind it
                // either.
                if self.onboarding.is_some() && self.overlay.is_none() {
                    cx.notify();
                    return;
                }
                if self.share_options.is_some() {
                    self.close_share_options();
                    cx.notify();
                    return;
                }
                if self.space_browse.is_some() {
                    self.space_browse = None;
                    self.space_rooms = None;
                    cx.notify();
                    return;
                }
                if self.admin_close_level() {
                    // The search field of the dialog may hold the focus:
                    // destroyed with it, it leaves the window without a focus
                    // and Escape no longer closes the next surface.
                    self.focus.focus(window, cx);
                    cx.notify();
                    return;
                }
                if self.emoji_picker.is_some() {
                    self.close_emoji_picker(window, cx);
                    cx.notify();
                    return;
                }
                if self.transcript_summary_open() {
                    self.transcript_summary_close(cx);
                    cx.notify();
                    return;
                }
                if self.transcript_end_confirm {
                    self.cancel_transcript_end();
                    cx.notify();
                    return;
                }
                if self.member_menu.take().is_some() {
                    self.queue_voice_hover(None, cx);
                    cx.notify();
                    return;
                }
                if self.message_menu.take().is_some() {
                    self.after_message_menu_closed();
                    self.focus.focus(window, cx);
                    cx.notify();
                    return;
                }
                if self.thread_panel.menu {
                    self.thread_panel.menu = false;
                    cx.notify();
                    return;
                }
                if self.overlay.is_none()
                    && self.image_gallery.is_none()
                    && self.board_library.is_some()
                {
                    self.close_board_library(window, cx);
                    return;
                }
                // Open thread, without a dialog nor a reply in progress: Escape
                // goes back to the room.
                if self.overlay.is_none()
                    && self.image_gallery.is_none()
                    && self.reply.is_none()
                    && self.edit.is_none()
                    && self.open_thread_root().is_some()
                {
                    self.close_thread(window, cx);
                    self.composer
                        .update(cx, |input, cx| input.focus(window, cx));
                    return;
                }
                if self
                    .overlay
                    .as_ref()
                    .is_some_and(|o| matches!(o.kind, OverlayKind::MessagePreview(_)))
                    && self.inline.as_ref().is_some_and(|p| p.detached)
                {
                    self.stop_inline(window);
                }
                self.cancel_chat_video();
                self.cancel_message_preview();
                // Closing the dialog cuts the listening of the trimmer: no
                // playback survives the surface that started it.
                self.stop_import_audition("close");
                self.clear_import_trim();
                for path in self.import_temp_paths() {
                    self.backend.dispatch(Action::DiscardImport(path.into()));
                }
                if let Some(image) = self.login_qr.take() {
                    let _ = window.drop_image(image);
                }
                self.login_qr_password = None;
                self.login_qr_baseline = None;
                self.login_qr_connected = None;
                if let Some(id) = self.overlay.as_ref().and_then(|overlay| overlay.request) {
                    self.backend.dispatch(Action::CancelOperation(id));
                }
                if let Some(request) = self.opening_media.take() {
                    self.backend.dispatch(Action::CancelMedia(request));
                }
                self.stop_player(window);
                self.overlay = self.previous_overlay.take();
                self.clear_import_bounds();
                self.image_gallery = None;
                self.image_drag = None;
                self.error = None;
                if let Some(lib) = &self.board_library {
                    self.board_search[lib.search_index()]
                        .update(cx, |input, cx| input.focus(window, cx));
                } else {
                    self.composer
                        .update(cx, |input, cx| input.focus(window, cx));
                }
            }
            UiAction::RegenerateLoginQr => {
                // The password is kept as long as the window is open: a new
                // code does not ask for it again.
                let Some(password) = self.login_qr_password.clone() else {
                    return;
                };
                if self.preview_mode {
                    self.preview_login_qr(window, cx);
                    return;
                }
                let id = self.next_request();
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = Some(id);
                    overlay.error = None;
                    overlay.data = Value::Null;
                }
                if let Some(image) = self.login_qr.take() {
                    let _ = window.drop_image(image);
                }
                self.login_qr_connected = None;
                self.backend.dispatch(Action::LoginQr { id, password });
            }
            UiAction::Submit => {
                if self.preview_mode
                    && self.overlay.as_ref().is_some_and(|o| {
                        matches!(o.kind, OverlayKind::Form(FormKind::DeleteAccount))
                    })
                {
                    self.preview_settings_action("account-delete", "");
                    return;
                }
                #[cfg(debug_assertions)]
                if self.preview_mode
                    && self.overlay.as_ref().is_some_and(|o| {
                        matches!(
                            o.kind,
                            OverlayKind::Form(FormKind::EditSound | FormKind::EditMeme)
                        )
                    })
                {
                    let fields: serde_json::Map<String, Value> = self
                        .overlay
                        .as_ref()
                        .unwrap()
                        .fields
                        .iter()
                        .map(|f| (f.key.into(), json!(f.input.value(cx).to_string())))
                        .collect();
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-submission.json"),
                        json!(fields).to_string(),
                    );
                    return;
                }
                self.submit_form(window, cx);
            }
            UiAction::Login => {
                // Sign-up: the main button runs the current step.
                if self.register {
                    self.act(UiAction::RegisterNext, window, cx);
                } else {
                    self.sign_in(cx);
                }
            }
            UiAction::Send => {
                if self.send_attachment_draft(cx) {cx.notify();return;}
                let Some(room) = self.preferences.active_room.clone() else {
                    return;
                };
                let text = self.composer.read(cx).value().to_string();
                if text.trim().is_empty() || !self.can_write() {
                    return;
                }
                let transaction = uuid::Uuid::new_v4().to_string();
                let dive = self.open_thread_root().map(str::to_owned);
                // A reply to a message of a thread leaves in this thread (the
                // engine routes it): the thread is noted for its view and for
                // the "Separate threads" mode. Open thread: any sending leaves
                // there.
                let thread = match &dive {
                    Some(root) if self.edit.is_none() => Some(root.clone()),
                    _ => self
                        .reply
                        .as_ref()
                        .filter(|_| self.edit.is_none())
                        .and_then(|reply| self.active_messages().iter().find(|m| &m.event_id == reply))
                        .and_then(threads::reply_thread)
                        .map(|thread| thread.root_id),
                };
                self.pending.push(PendingMessage {
                    room: room.clone(),
                    transaction: transaction.clone(),
                    text: text.clone(),
                    reply: self.reply.clone(),
                    edit: self.edit.clone(),
                    thread: thread.clone(),
                    error: None,
                    server_event: None,
                    created: chrono::Utc::now().timestamp_millis(),
                });
                self.backend.dispatch(Action::Send {
                    room: room.clone(),
                    text,
                    reply: self.reply.take(),
                    edit: self.edit.take(),
                    thread,
                    transaction,
                });
                self.pin_ui.composer_target = None;
                self.composer
                    .update(cx, |input, cx| input.set_value("", window, cx));
                match &dive {
                    // In a thread, the room was not read: its marker stays.
                    Some(root) => {
                        self.thread_panel.drafts.remove(root);
                    }
                    None => {
                        self.preferences.drafts.remove(&room);
                        // Writing counts as reading (the last message, sender
                        // included, sendings in progress aside). Without this
                        // call, the marker would only move at the echo of the
                        // timeline: a change of room in between would leave it
                        // behind and bring unread messages back that were
                        // already read.
                        self.mark_room_read(&room);
                    }
                }
                self.persist();
                self.refresh_list();
                self.backend.dispatch(Action::Typing {
                    room,
                    active: false,
                });
            }
            UiAction::RetryPending(transaction) => {
                let Some(pending) = self
                    .pending
                    .iter_mut()
                    .find(|pending| pending.transaction == transaction)
                else {
                    return;
                };
                // The error disappears before the dispatch: a second click
                // during the flight cannot send a second request.
                let Some(action) = retry_action(pending) else {
                    return;
                };
                pending.error = None;
                self.backend.dispatch(action);
                cx.notify();
            }
            UiAction::Reply(event) if self.open_thread_root() == Some(event.as_str()) => {
                // In the open thread, replying to the root is writing to the
                // thread.
                self.reply = None;
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            UiAction::Reply(event) if self.threads_separate() && self.open_thread_root().is_none() => {
                // Separate threads: "Reply" opens the thread of the message, or
                // starts one on an ordinary message.
                let root = self
                    .active_messages()
                    .iter()
                    .find(|message| message.event_id == event)
                    .map(|target| {
                        threads::reply_thread(target)
                            .map(|thread| thread.root_id)
                            .unwrap_or_else(|| event.clone())
                    });
                match root {
                    Some(root) => {
                        self.reply = None;
                        self.open_thread(root, true, window, cx);
                    }
                    None => {
                        self.reply = Some(event);
                        self.edit = None;
                        self.composer
                            .update(cx, |input, cx| input.focus(window, cx));
                    }
                }
            }
            UiAction::OpenThread(root) => self.open_thread(root, false, window, cx),
            UiAction::CloseThread => {
                self.close_thread(window, cx);
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            UiAction::ThreadsMenu => {
                self.thread_panel.menu = !self.thread_panel.menu;
                if self.thread_panel.menu {
                    self.thread_panel.menu_opened += 1;
                    self.thread_panel.list_scroll.set_offset(point(px(0.), px(0.)));
                }
                cx.notify();
            }
            UiAction::KickReconnect => {
                if let Some((room, _)) = self.voice_kick.take() {
                    self.act(UiAction::JoinVoice(room), window, cx);
                }
                cx.notify();
            }
            UiAction::KickDismiss => {
                self.voice_kick = None;
                cx.notify();
            }
            UiAction::ThreadFilter(filter) => {
                self.thread_panel.filter = threads::ThreadFilter::from_key(filter);
                cx.notify();
            }
            UiAction::FollowThread(root, follow) => self.follow_thread(root, follow, cx),
            UiAction::Reply(event) => {
                self.remember_preview_target(&event);
                self.close_message_preview_if_open(window);
                self.reply = Some(event);
                self.edit = None;
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            UiAction::Edit(event) => {
                if let Some(message) = self
                    .active_messages()
                    .iter()
                    .find(|message| message.event_id == event)
                    .or_else(|| self.preview_message(&event))
                {
                    if message.sender_id != self.user_id() {
                        return;
                    }
                    let text = message.text.clone();
                    self.remember_preview_target(&event);
                    self.close_message_preview_if_open(window);
                    self.edit = Some(event);
                    self.reply = None;
                    self.composer
                        .update(cx, |input, cx| input.set_value(text, window, cx));
                    self.composer
                        .update(cx, |input, cx| input.focus(window, cx));
                }
            }
            UiAction::CancelReply => {
                self.reply = None;
                self.edit = None;
                self.pin_ui.composer_target = None;
            }
            UiAction::ScrollChatToBottom => {
                // Release the anchor of the unread banner, stick to the bottom
                // again, mark as read, and the arrow disappears (the "at the
                // bottom" state is read again at render).
                let count = self.list.item_count();
                self.list.scroll_to(ListOffset {
                    item_ix: count,
                    offset_in_item: px(0.),
                });
                if let Some(room) = self.preferences.active_room.clone() {
                    self.mark_room_read(&room);
                }
                self.chat_new_below = false;
                cx.notify();
            }
            UiAction::Jump(event)
                if self.open_thread_root().is_some()
                    && self.thread_panel.anchors.iter().any(|(_, id)| *id == event) =>
            {
                // Message of the open thread: scroll to it, the room stays
                // hidden.
                if let Some((item, _)) = self.thread_panel.anchors.iter().find(|(_, id)| *id == event) {
                    self.thread_panel.scroll.scroll_to_item(*item);
                }
                self.close_message_preview_if_open(window);
                self.highlight_message(event, cx);
                cx.notify();
            }
            UiAction::Jump(event) => {
                if let Some(index) = self
                    .active_messages()
                    .iter()
                    .position(|m| m.event_id == event)
                {
                    if let Some(row) = albums::row_for_message(&self.chat_rows, index) {
                        // Outside the open thread: back to the room, to the
                        // message.
                        if self.open_thread_root().is_some() {
                            self.close_thread(window, cx);
                        }
                        self.close_message_preview_if_open(window);
                        self.list.scroll_to_reveal_item(row);
                        self.highlight_message(event, cx);
                    } else if let Some(root) = self.active_messages()[index]
                        .thread
                        .as_ref()
                        .map(|thread| thread.root_id.clone())
                    {
                        // Thread reply removed from the room (Separate
                        // threads): open its thread.
                        self.open_thread(root, false, window, cx);
                    }
                } else {
                    self.open_message_preview(event, window, cx);
                }
            }
            UiAction::PreviewMessageClose => {
                self.close_message_preview_if_open(window);
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            UiAction::RefreshPins => {
                if let Some(room) = self.preferences.active_room.clone() {
                    self.pin_ui.errors.remove(&room);
                    if !self.preview_mode {
                        self.backend.dispatch(Action::Pins(room));
                    }
                    #[cfg(debug_assertions)]
                    if self.preview_mode {
                        let _ = std::fs::write(
                            self.backend.directory.join("preview-pins-retry"),
                            "retry",
                        );
                    }
                }
            }
            UiAction::React(event, emoji) => {
                if self.preview_mode {
                    #[cfg(debug_assertions)]
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-reaction.json"),
                        json!({"room":self.preferences.active_room,"event":event,"emoji":emoji})
                            .to_string(),
                    );
                    return;
                }
                if let Some(room) = &self.preferences.active_room {
                    let own_reaction = self
                        .active_messages()
                        .iter()
                        .find(|message| message.event_id == event)
                        .and_then(|message| message.reactions.as_ref())
                        .and_then(|reactions| {
                            reactions.iter().find(|reaction| reaction.emoji == emoji)
                        })
                        .and_then(|reaction| reaction.event_ids.get(self.user_id()))
                        .cloned();
                    if let Some(event) = own_reaction {
                        self.backend.dispatch(Action::Delete {
                            room: room.clone(),
                            event,
                        });
                    } else {
                        self.backend.dispatch(Action::React {
                            room: room.clone(),
                            event,
                            emoji,
                        });
                    }
                }
            }
            UiAction::Pin(event) => {
                if let Some(room) = &self.preferences.active_room {
                    self.backend.dispatch(Action::Pin {
                        room: room.clone(),
                        event,
                    });
                }
            }
            UiAction::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                #[cfg(debug_assertions)]
                if self.preview_mode && self.room_dialog.is_some() {
                    let clipboard = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text())
                        .unwrap_or_default();
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-room-action.json"),
                        json!({ "action": "copy-id", "text": text, "clipboard": clipboard })
                            .to_string(),
                    );
                }
                #[cfg(debug_assertions)]
                if self.preview_mode
                    && self.overlay.is_none()
                    && self.preferences.panels.iter().any(|panel| panel == "transcription")
                {
                    // Local border of the Copy button of the module: the text
                    // sent to the clipboard is exactly the displayed corpus.
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-transcript-copy.json"),
                        json!({ "text": text }).to_string(),
                    );
                }
                self.notice = Some((t("gpui.ui.copied").into(), Instant::now()));
                log::info!("[Sion GPUI] texte copié : {text}");
            }
            UiAction::ChatVideo => self.open_chat_video(window, cx),
            UiAction::VideoAnalyze => self.analyze_chat_video(cx),
            UiAction::VideoAutoImport => self.auto_import_chat_video(cx),
            UiAction::VideoInstall => self.start_chat_video(crate::chat_video::Step::Install),
            UiAction::VideoDownload => self.download_chat_video(cx),
            UiAction::VideoAttach => self.attach_chat_video(cx),
            UiAction::VideoQuality(height) => {
                if let Some(video) = &mut self.chat_video
                    && video.request.is_none() {
                        video.height = Some(height);
                    }
            }
            // Choosing a browser tries again with it, unless it has several
            // profiles: their list shows, and a line tries again.
            UiAction::VideoBrowser(browser) => self.pick_chat_video_browser(browser, cx),
            UiAction::VideoBrowserAdvanced => self.toggle_chat_video_browser_advanced(),
            UiAction::BrowserProfile(flow, browser, dir) => match flow {
                video_sites::BrowserFlow::Chat => self.pick_chat_video_profile(browser, &dir, cx),
                video_sites::BrowserFlow::Board => self.import_url_browser_profile(browser, &dir, cx),
            },
            UiAction::BrowserAlways(flow) => match flow {
                video_sites::BrowserFlow::Chat => self.toggle_chat_video_always(),
                video_sites::BrowserFlow::Board => self.import_url_browser_always(cx),
            },
            UiAction::BrowserChange(flow) => match flow {
                video_sites::BrowserFlow::Chat => self.change_chat_video_browser(),
                video_sites::BrowserFlow::Board => self.import_url_browser_change(cx),
            },
            UiAction::VideoSiteAlways(site) => self.toggle_video_site_always(site),
            UiAction::VideoSiteForget(site) => self.forget_video_site(site),
            UiAction::VideoAttachLocal => self.attach_local_chat_video(window, cx),
            UiAction::Upload => self.pick_attachments(),
            UiAction::RemoveAttachment(id) => self.remove_attachment(&id,window),
            UiAction::RetryAttachment(id) => self.retry_attachment(&id),
            UiAction::CompressAttachment(id) => self.compress_attachment(&id),
            UiAction::Emoji(emoji) => {
                self.composer.update(cx, |input, cx| {
                    input.insert(emoji, window, cx);
                    input.focus(window, cx);
                });
                // The "@" button inserts the marker then opens the list.
                self.sync_autocomplete(cx);
                cx.notify();
            }
            UiAction::EmojiPicker(event) => {
                let target = if event.is_empty() {
                    EmojiTarget::Composer
                } else {
                    EmojiTarget::Reaction {
                        room: self.preferences.active_room.clone().unwrap_or_default(),
                        event,
                    }
                };
                self.open_emoji_picker(target, window, cx);
            }
            UiAction::BoardCategoryValue(value) => {
                if let Some(field) = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == "category"))
                {
                    field
                        .input.set_value(value, window, cx);
                }
            }
            UiAction::BoardTest => self.test_board_sound(cx),
            UiAction::BoardEmoji => self.open_emoji_picker(EmojiTarget::BoardField, window, cx),
            UiAction::PollEmoji(index) => {
                self.open_emoji_picker(EmojiTarget::PollField(index), window, cx)
            }
            UiAction::PollDeadline(key) => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.data["poll_deadline"] = json!(key);
                    overlay.data["poll_deadline_open"] = json!(false);
                }
                cx.notify();
            }
            UiAction::PollDeadlineToggle => {
                if let Some(overlay) = &mut self.overlay {
                    let open = overlay.data["poll_deadline_open"].as_bool() == Some(true);
                    overlay.data["poll_deadline_open"] = json!(!open);
                }
                cx.notify();
            }
            UiAction::PollAnswerAdd => {
                let Some(overlay) = &self.overlay else { return };
                if !matches!(overlay.kind, OverlayKind::Form(FormKind::Poll)) {
                    return;
                }
                // First free key: no answer is ever removed from the middle, so
                // the order of the form stays that of the array.
                let Some(key) = poll::POLL_ANSWER_KEYS
                    .iter()
                    .copied()
                    .find(|key| !overlay.fields.iter().any(|field| field.key == *key))
                else {
                    return;
                };
                let input = cx.new(|cx| InputState::new(window, cx));
                self.form_subscriptions
                    .push(cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify()));
                if let Some(overlay) = &mut self.overlay {
                    let position = overlay
                        .fields
                        .iter()
                        .position(|field| field.key == "ends")
                        .unwrap_or(overlay.fields.len());
                    overlay.fields.insert(
                        position,
                        Field {
                            key,
                            label: t("poll.option"),
                            input: components::FieldInput::Line(input),
                            required: false,
                            secret: false,
                        },
                    );
                }
                // The prompt text follows the rank of the answer.
                let rank = poll::POLL_ANSWER_KEYS
                    .iter()
                    .position(|candidate| *candidate == key)
                    .map(|rank| rank + 1)
                    .unwrap_or_default();
                if let Some(field) = self
                    .overlay
                    .as_ref()
                    .and_then(|overlay| overlay.fields.iter().find(|field| field.key == key))
                {
                    field.input.set_placeholder(format!("{} {rank}", t("poll.option")), window, cx);
                }
                cx.notify();
            }
            UiAction::PollAnswerRemove(index) => {
                let Some(overlay) = &mut self.overlay else {
                    return;
                };
                let used = poll::POLL_ANSWER_KEYS
                    .iter()
                    .filter(|key| overlay.fields.iter().any(|field| field.key == **key))
                    .count();
                // There are always at least two answers.
                if used <= 2 {
                    return;
                }
                if let Some(key) = poll::POLL_ANSWER_KEYS.get(index) {
                    overlay.fields.retain(|field| field.key != *key);
                }
                cx.notify();
            }
            UiAction::ClearBoardEmoji => {
                self.emoji_picker = None;
                if let Some(field) = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == "emoji"))
                {
                    field
                        .input.set_value("", window, cx);
                }
            }
            UiAction::EmojiGroup(group) => {
                if let Some(picker) = &mut self.emoji_picker {
                    picker.group = group;
                }
            }
            UiAction::PickEmoji(value) => self.pick_emoji(value, window, cx),
            UiAction::EmojiTab(gif) => self.emoji_tab(gif, window, cx),
            UiAction::EnableGifs => {
                self.preferences.enable_gifs = true;
                self.persist();
                self.request_gifs(cx);
            }
            UiAction::RetryGifs => self.request_gifs(cx),
            UiAction::PickGif(id) => {
                let gif = self
                    .emoji_picker
                    .as_ref()
                    .filter(|p| p.target == EmojiTarget::Composer && p.gif)
                    .and_then(|p| p.gifs.iter().find(|gif| gif.id == id))
                    .cloned();
                if let (Some(gif), Some(room)) = (gif, self.preferences.active_room.clone()) {
                    if !self.can_write() {
                        return;
                    }
                    self.emoji_picker = None;
                    if self.preview_mode {
                        #[cfg(debug_assertions)]
                        let _ = std::fs::write(
                            self.backend.directory.join("preview-gif-send.json"),
                            json!({"room":room,"url":gif.url}).to_string(),
                        );
                    } else {
                        self.backend
                            .dispatch(Action::SendGif { room, url: gif.url });
                    }
                    self.composer
                        .update(cx, |input, cx| input.focus(window, cx));
                }
            }
            UiAction::Query(kind, term) => self.overlay_query(kind, term),
            UiAction::Mutate(kind, target, fields) => {
                let id = self.next_request();
                let room = self
                    .overlay
                    .as_ref()
                    .map(|overlay| overlay.room.clone())
                    .or_else(|| self.preferences.active_room.clone())
                    .unwrap_or_default();
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = Some(id);
                    overlay.error = None;
                }
                self.backend.dispatch(Action::Mutate {
                    id,
                    kind,
                    room,
                    target,
                    fields,
                });
            }
            UiAction::Check(key) => {
                if let Some(overlay) = &mut self.overlay {
                    let current = overlay.flags.entry(key).or_default();
                    *current = !*current;
                }
            }
            UiAction::ToggleSetting(key) => {
                self.toggle_setting(key, window, cx);
                // Going to the custom quality unfolds "Advanced settings" in
                // the options window.
                if key == "share-auto-quality"
                    && self.preferences.share_quality_mode == "custom"
                    && self.share_options.is_some()
                    && let Some(options) = &mut self.share_options {
                        options.advanced_open = true;
                    }
            }
            UiAction::Accent(accent) => {
                self.preferences.accent_custom = Some(accent);
                self.preferences.accent = accent;
                self.palette = Palette::new(&self.preferences);
                component_theme(&self.preferences, cx);
                self.persist();
            }
            UiAction::Font(delta) => {
                self.preferences.font_size = (self.preferences.font_size + delta).clamp(11., 22.);
                component_theme(&self.preferences, cx);
                self.persist();
            }
            UiAction::Logout => {
                // Asks for a confirmation before the session closes.
                self.open_form(FormKind::LogoutConfirm, String::new(), window, cx);
            }
            UiAction::Avatar => {
                if self.avatar_uploading {
                    return;
                }
                self.account_notice = None;
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    // The preview has no file picker: the editor opens on a
                    // deterministic picture (harness).
                    self.preview_settings_action("account-avatar", "");
                    self.open_crop(
                        crate::image_crop::Target::Account,
                        crate::image_crop::fixture(1200, 800),
                        window,
                        cx,
                    );
                    return;
                }
                self.avatar_uploading = true;
                self.backend.dispatch(Action::ProfileAvatar);
            }
            UiAction::CropConfirm => self.crop_confirm(window, cx),
            UiAction::CropCancel => self.crop_cancel(window, cx),
            UiAction::RoomAvatar(room) => {
                if room.is_empty() {
                    return;
                }
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.open_crop(
                        crate::image_crop::Target::Room(room),
                        crate::image_crop::fixture(1200, 800),
                        window,
                        cx,
                    );
                    return;
                }
                let id = self.next_request();
                self.backend.dispatch(Action::RoomAvatar { id, room });
            }
            UiAction::DismissVerification => {
                self.verification_dismissed = true;
                if !self.preview_mode
                    && self
                        .trust
                        .as_ref()
                        .is_some_and(|trust| account_devices::verification_active(trust.etape))
                {
                    let id = self.next_request();
                    self.backend.dispatch(Action::Mutate {
                        id,
                        kind: Mutation::CancelVerify,
                        room: String::new(),
                        target: String::new(),
                        fields: Value::Null,
                    });
                }
                cx.notify();
            }
            UiAction::DismissError => {
                self.dismiss_error();
                cx.notify();
            }
            UiAction::OpenTranscriptionSettings => {
                self.open_transcription_settings(window, cx)
            }
            UiAction::PickCameraBackground => {
                let request = self.camera_background_requests.start();
                if let Some(modal) = self.camera_modal.as_mut() {
                    modal.local_error = None;
                }
                self.backend
                    .dispatch(Action::PickCameraBackground { request });
                cx.notify();
            }
            UiAction::CameraOption(key, value) => {
                if key == "device" {
                    self.preferences.camera_device = value.as_str().unwrap_or_default().into();
                    self.apply_camera_settings();
                } else {
                    // A single logic for the effects, from the Settings too:
                    // versioned, only a success is persisted.
                    self.apply_camera_effect_patch(key, value, cx);
                }
            }
            UiAction::BrowseBoard(meme) => self.toggle_board_library(meme, window, cx),
            UiAction::BoardCategory(meme, category) => {
                self.board_category[usize::from(meme)] = category;
                self.board_top[usize::from(meme)] = false;
                self.preferences.board_categories = self.board_category.clone();
                self.preferences.board_top = self.board_top;
                self.persist();
            }
            UiAction::BoardTab(voices) => {
                self.board_voice_tab = voices;
                // Leaving the Voice tab closes the inline form: its surface is
                // no longer painted. A generation in flight is cancelled.
                if !voices {
                    let fermeture = self.voice_panel.fermer();
                    self.voice_panel_fermeture(fermeture);
                    // The form is no longer painted: its probes must not stay
                    // in the trace of an earlier frame.
                    self.voice_panel_purger_sondes();
                    cx.notify();
                }
            }
            UiAction::VoicePanel(commande) => {
                self.voice_panel_commande(commande, window, cx);
            }
            UiAction::BoardTop(meme) => {
                self.board_top[usize::from(meme)] = !self.board_top[usize::from(meme)];
                self.board_category[usize::from(meme)].clear();
                self.preferences.board_categories = self.board_category.clone();
                self.preferences.board_top = self.board_top;
                self.persist();
            }
            UiAction::BoardVolume(meme, value) => {
                if value.is_finite() {
                    if meme {
                        self.preferences.meme_volume = value.clamp(0., 1.);
                    } else {
                        self.preferences.sound_volume = value.clamp(0., 1.);
                    }
                    self.persist();
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::Devices(
                            self.preferences.clone(),
                        ));
                }
            }
            UiAction::BoardEnabled(meme) => {
                if meme {
                    self.preferences.memeboard_enabled = !self.preferences.memeboard_enabled;
                } else {
                    self.preferences.soundboard_enabled = !self.preferences.soundboard_enabled;
                }
                self.persist();
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::Devices(
                        self.preferences.clone(),
                    ));
            }
            UiAction::BoardFavorite(meme, id) => {
                let favorites = if meme {
                    &mut self.preferences.meme_favorites
                } else {
                    &mut self.preferences.sound_favorites
                };
                if favorites.contains(&id) {
                    favorites.retain(|entry| entry != &id);
                } else {
                    favorites.push(id);
                }
                self.persist();
            }
            UiAction::Preview(url, name) => {
                self.image_gallery = None;
                self.request_media(url, name, window);
            }
            UiAction::Save(url, name) => {
                // No save as long as the current picture is not painted (the
                // button is missing, this covers a direct path).
                if self.image_gallery.is_some()
                    && !self
                        .overlay
                        .as_ref()
                        .is_some_and(|o| matches!(o.kind, OverlayKind::Image { .. }))
                {
                    return;
                }
                // Preview: also record the target really aimed at, which the
                // harness compares with the displayed picture.
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-save.json"),
                        json!({"url": url, "name": name}).to_string(),
                    );
                }
                // Stored in the download folder without a question; the line
                // appears in the centre (downloads.rs).
                let dir = self.download_dir();
                self.start_download(url, name, downloads::DownloadTarget::Folder(dir), cx);
            }
            UiAction::CopyImage(url) => {
                // Same guard as `Save`: nothing as long as the picture of the
                // gallery is not painted (the button is then missing).
                if self.image_gallery.is_some()
                    && !self
                        .overlay
                        .as_ref()
                        .is_some_and(|o| matches!(o.kind, OverlayKind::Image { .. }))
                {
                    return;
                }
                let request = self.next_request();
                self.image_copy = Some((request, url.clone(), false));
                // Preview: record the target really aimed at; the real action
                // leaves all the same, its only effect is the clipboard of the
                // computer.
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-copy-image.json"),
                        json!({"request": request, "url": url}).to_string(),
                    );
                }
                self.backend.dispatch(Action::CopyImage { request, url });
            }
            UiAction::OpenChatImage(event, image) => self.open_chat_image(&event, &image, window, cx),
            UiAction::ImageNavigate(direction) => self.navigate_image(direction, window, cx),
            UiAction::ImageZoom => {
                self.image_viewer_scroll.set_offset(point(px(0.), px(0.)));
                if let Some(overlay) = &mut self.overlay {
                    let zoomed = overlay.data["zoomed"].as_bool().unwrap_or(false);
                    overlay.data["zoomed"] = json!(!zoomed);
                }
            }
            UiAction::ImageReply => self.reply_from_gallery(window, cx),
            UiAction::ExportPreferences => self.export_preferences(),
            UiAction::ImportPreferences => self.import_preferences(cx),
            UiAction::Native(command, fields) => {
                if !self.preview_mode && self.overlay.as_ref().is_some_and(|o| o.request.is_some())
                {
                    return;
                }
                if matches!(command, "asr-select" | "asr-model")
                    && let Some(preset) = fields["model"].as_str() {
                        if self.preferences.transcription_preset != preset {
                            self.preferences.transcription_model = None;
                        }
                        self.preferences.transcription_preset = preset.into();
                        self.transcription_ready.borrow_mut().take();
                        self.persist();
                    }
                if self.preview_mode {
                    self.preview_settings_action(
                        command,
                        fields["tool"].as_str().unwrap_or_default(),
                    );
                    if self.preview_model_action(command, &fields) {
                        return;
                    }
                    self.preview_advanced_action(command, &fields, window, cx);
                    return;
                }
                let id = self.next_request();
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = Some(id);
                    overlay.error = None;
                    overlay.success = None;
                    if matches!(overlay.kind, OverlayKind::Page(Page::About))
                        && overlay.data.is_object()
                    {
                        overlay.data["settings_section"] =
                            Self::advanced_section(command, &fields).into();
                    }
                    if overlay.data.is_object() {
                        overlay
                            .data
                            .as_object_mut()
                            .unwrap()
                            .remove("settings_message");
                    }
                }
                if command == "settings-cache-purge" {
                    self.stop_inline(window);
                    self.opening_media = None;
                    self.stop_player(window);
                }
                self.backend.dispatch(Action::Native {
                    id,
                    command: command.into(),
                    fields,
                });
            }
            UiAction::LocalPreview(path) => {
                // DEMO harness of the Voice pane: counts the real listening of
                // the result (the playback path stays `open_file` below).
                #[cfg(debug_assertions)]
                if self.voice_panel_demo()
                    && self
                        .voice_panel
                        .resultat
                        .as_ref()
                        .is_some_and(|resultat| resultat.chemin == path)
                {
                    self.voice_panel_demo_compteur("player");
                }
                self.close_image_gallery(window);
                self.previous_overlay = self.overlay.take();
                self.open_file(path, None, window, cx);
            }
            UiAction::Summarize => self.summarize_transcript(cx),
            UiAction::TranscriptTab(history) => {
                self.transcript_tab_history = history;
                self.transcript_viewed = None;
                self.cancel_transcript_end();
                if history {
                    self.log_transcript_history_sources();
                }
            }
            UiAction::TranscriptView(viewed) => {
                let key = viewed.clone();
                self.transcript_viewed = viewed;
                self.cancel_transcript_end();
                if let Some(key) = key.filter(|key| {
                    !key.is_empty() && !key.starts_with("legacy:")
                }) {
                    self.request_transcript_history(key.clone());
                    self.transcript_delete_charger_faits(key, cx);
                }
            }
            UiAction::TranscriptRetry => {
                let key = if self.transcript_tab_history {
                    self.transcript_viewed.clone().filter(|key| {
                        !key.is_empty() && !key.starts_with("legacy:")
                    })
                } else {
                    None
                };
                if let Some(room) = key.or_else(|| self.transcript_voice_room()) {
                    self.retry_transcript_history(room);
                }
                cx.notify();
            }
            UiAction::TranscriptEndAsk => {
                let Some(room) = self.transcript_voice_room() else {
                    return;
                };
                if !self.voice.connected {
                    return;
                }
                if self.transcript_end_confirm {
                    self.cancel_transcript_end();
                    cx.notify();
                } else {
                    if self.transcript_tab_history
                        || !self
                            .preferences
                            .panels
                            .iter()
                            .any(|panel| panel == "transcription")
                    {
                        return;
                    }
                    let model = self.transcript_model(&room);
                    let Some(session) = model.active_id().map(str::to_owned) else {
                        return;
                    };
                    self.transcript_end_room = Some(room);
                    self.transcript_end_session = Some(session);
                    self.transcript_end_confirm = true;
                    cx.notify();
                }
            }
            UiAction::TranscriptEndCancel => {
                self.cancel_transcript_end();
                cx.notify();
            }
            UiAction::TranscriptEndForAll => self.transcript_end_for_all(cx),
            UiAction::UpdateCheck => {
                self.check_updates(true);
                cx.notify();
            }
            UiAction::UpdateInstall => {
                self.install_update();
                cx.notify();
            }
            UiAction::UpdateLater => {
                self.dismiss_update();
                cx.notify();
            }
            UiAction::UpdateNotes => {
                self.open_update_notes();
                cx.notify();
            }
            UiAction::UpdateNotesClose => {
                self.close_update_notes();
                cx.notify();
            }
            UiAction::UpdateBubbleClose => {
                self.close_update_bubble();
                cx.notify();
            }
            UiAction::PendingLinkForget => {
                self.forget_pending_link();
                cx.notify();
            }
            UiAction::UpdateReleasePage => self.open_update_release_page(),
            UiAction::UpdateBeta(enabled) => {
                self.set_beta_updates(enabled);
                cx.notify();
            }
            UiAction::DownloadsToggle => {
                self.toggle_downloads();
                cx.notify();
            }
            UiAction::DownloadsClose => {
                self.close_downloads();
                cx.notify();
            }
            UiAction::DownloadsFilter(filter) => {
                self.set_download_filter(filter);
                cx.notify();
            }
            UiAction::DownloadsClear => {
                self.clear_downloads();
                cx.notify();
            }
            UiAction::DownloadsOpenFolder => self.open_download_dir(),
            UiAction::DownloadsPickFolder => self.pick_download_dir(cx),
            UiAction::DownloadsResetFolder => {
                self.reset_download_dir();
                cx.notify();
            }
            UiAction::DownloadOpen(id) => self.open_download(id),
            UiAction::DownloadReveal(id) => self.reveal_download(id),
            UiAction::DownloadCancel(id) => {
                self.cancel_download(id);
                cx.notify();
            }
            UiAction::DownloadRetry(id) => self.retry_download(id, cx),
            UiAction::DownloadRemove(id) => {
                self.remove_download(id);
                cx.notify();
            }
            UiAction::SaveAs(url, name) => {
                self.start_download(url, name, downloads::DownloadTarget::Ask, cx);
            }
            UiAction::TranscriptMic(want_armed) => {
                self.transcript_mic(want_armed, window, cx)
            }
            UiAction::TranscriptBannerJoin { room, session } => {
                self.transcript_banner_join(room, session, window, cx)
            }
            UiAction::TranscriptBannerDismiss(key) => {
                self.transcript_banner_dismissed = Some(key);
                cx.notify();
            }
            UiAction::TranscriptSummaryRetry => self.transcript_summary_retry(cx),
            UiAction::TranscriptSummaryRepublish => self.transcript_summary_republish(cx),
            UiAction::TranscriptSummaryView(want) => self.transcript_summary_view(want, cx),
            UiAction::TranscriptSummaryCopy => self.transcript_summary_copy(cx),
            UiAction::TranscriptExport => self.transcript_export(cx),
            UiAction::TranscriptDeleteMine => {
                self.transcript_delete_demander(crate::transcript_delete::ModeSuppression::Own, cx)
            }
            UiAction::TranscriptDeleteAll => {
                self.transcript_delete_demander(crate::transcript_delete::ModeSuppression::All, cx)
            }
            UiAction::TranscriptDeleteConfirm => {
                if let Some((_, mode)) = self.transcript_delete.confirmation.take() {
                    self.transcript_delete_confirmer(mode, cx);
                }
                cx.notify();
            }
            UiAction::TranscriptDeleteCancel => {
                self.transcript_delete.confirmation = None;
                cx.notify();
            }
            UiAction::TranscriptDeleteResume => {
                if let Some(room) = self
                    .transcript_viewed
                    .clone()
                    .filter(|key| !key.is_empty() && !key.starts_with("legacy:"))
                {
                    self.transcript_delete_reprendre(room, cx);
                }
                cx.notify();
            }
            UiAction::TranscriptSummaryClose => self.transcript_summary_close(cx),
            UiAction::PlayerPause => {
                if let Some(Overlay {
                    kind: OverlayKind::Player(player),
                    ..
                }) = &self.overlay
                {
                    if player.ended() {
                        self.seek_popup(0, window);
                    } else {
                        player.toggle_pause();
                    }
                }
            }
            UiAction::PlayerSeek(delta) => {
                if let Some(Overlay {
                    kind: OverlayKind::Player(player),
                    ..
                }) = &self.overlay
                {
                    let offset = (player.position_ms() as i64 + delta)
                        .clamp(0, player.info.duration_ms.saturating_sub(1) as i64)
                        as u64;
                    let path = player.path.clone();
                    self.stop_player(window);
                    self.start_player_gain(path, offset, self.player_gain);
                }
            }
            UiAction::Share => {
                // The share button opens the options window when nothing is
                // published; during the share it stops it, and during a start
                // it cancels it.
                if self.voice.sharing || self.voice.share_starting {
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::Share);
                } else {
                    self.open_share_options(false);
                }
            }
            UiAction::MeetingShow(focus) => self.meeting_open_internal(focus, window, cx),
            UiAction::MeetingSystem => self.meeting_open_system(window, cx),
            UiAction::MeetingInternal => self.meeting_open_internal(None, window, cx),
            UiAction::MeetingClose => self.meeting_close(window, cx),
            UiAction::MeetingToggleMode => {
                if self.meeting.mode == meeting::MeetingMode::Closed {
                    self.meeting_open_internal(None, window, cx);
                } else {
                    self.meeting_close(window, cx);
                }
            }
            UiAction::MeetingToggle(key) => {
                let catalog = self.meeting_catalog();
                if meeting::toggle_selection(&mut self.meeting.selection, &catalog, &key) {
                    if self.meeting.focus.as_deref() == Some(key.as_str()) {
                        self.meeting.focus = None;
                    }
                    self.meeting_resync(window, cx);
                }
            }
            UiAction::MeetingOnly(key) => {
                let catalog = self.meeting_catalog();
                meeting::only_selection(&mut self.meeting.selection, &catalog, &key);
                self.meeting.focus = Some(key);
                self.meeting_resync(window, cx);
            }
            UiAction::MeetingAll => {
                let catalog = self.meeting_catalog();
                meeting::toggle_all(&mut self.meeting.selection, &catalog);
                self.meeting.focus = None;
                self.meeting_resync(window, cx);
            }
            UiAction::MeetingFocus(key) => {
                self.meeting.focus = Some(key);
                self.meeting_resync(window, cx);
            }
            UiAction::MeetingPick => {
                self.meeting.picking = !self.meeting.picking;
                cx.notify();
            }
            voice_action => self.voice_action(voice_action, window, cx),
        }
        cx.notify();
    }

    fn request_media(&mut self, url: String, name: String, window: &mut Window) {
        self.stop_inline(window);
        if let Some(request) = self.opening_media.take() {
            self.backend.dispatch(Action::CancelMedia(request));
        }
        self.stop_player(window);
        let request = self.next_request();
        self.opening_media = Some(request);
        self.backend
            .dispatch(Action::OpenMedia { request, url, name });
    }

    fn open_file(
        &mut self,
        path: PathBuf,
        name: Option<String>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.stop_inline(window);
        self.stop_player(window);
        self.player_title = Some(name.clone().unwrap_or_else(|| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into()
        }));
        let mut mime = mime_guess::from_path(&path)
            .first_or_octet_stream()
            .to_string();
        if mime == "application/octet-stream" {
            use std::io::Read;
            let mut header = [0; 64];
            if let Ok(count) =
                std::fs::File::open(&path).and_then(|mut file| file.read(&mut header))
            {
                mime = sion_matrix::type_mime(&header[..count]).into();
            }
        }
        if mime.starts_with("image/") {
            let request = self.next_request();
            self.opening_media = Some(request);
            let tx = self.backend.events.clone();
            self.backend.runtime.spawn_blocking(move || {
                let result = (|| -> anyhow::Result<Event> {
                    let image = crate::media::decode_image(std::fs::read(&path)?, 4096)?;
                    Ok(Event::PreviewImage {
                        request,
                        image,
                        name: name.unwrap_or_else(|| {
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into()
                        }),
                        path,
                    })
                })();
                let _ = tx.send_blocking(result.unwrap_or_else(|error| Event::MediaFailed {
                    request,
                    message: error.to_string(),
                }));
            });
        } else if crate::media::playable_mime(&mime) {
            self.start_player(path, 0);
        } else {
            self.backend.runtime.spawn_blocking(move || {
                if let Err(error) = open::that(path) {
                    log::warn!("Ouverture du fichier : {error}");
                }
            });
        }
    }

    /// Player window: same volume as the sounds and videos of the timeline.
    fn start_player(&mut self, path: PathBuf, offset: u64) {
        self.start_player_gain(path, offset, self.preferences.video_volume);
    }

    /// Opens a sound or a video away from the interface thread; the answer
    /// carries `request`.
    fn open_player(&self, request: u64, path: PathBuf, offset: u64, gain: f32) {
        let tx = self.backend.events.clone();
        self.backend.runtime.spawn_blocking(move || {
            let event = match crate::media::Player::open_with_state(path, offset, gain, true, tx.clone()) {
                Ok(player) => Event::PlayerOpened { request, player },
                Err(error) => Event::MediaFailed {
                    request,
                    message: error.to_string(),
                },
            };
            let _ = tx.send_blocking(event);
        });
    }

    fn start_player_gain(&mut self, path: PathBuf, offset: u64, gain: f32) {
        self.player_gain = gain.clamp(0., 3.);
        let request = self.next_request();
        self.opening_media = Some(request);
        self.notice = Some((t("gpui.ui.loading_media").into(), Instant::now()));
        self.open_player(request, path, offset, gain);
    }

    fn stop_player(&mut self, window: &mut Window) {
        if let Some(Overlay {
            kind: OverlayKind::Image { image, .. },
            ..
        }) = &self.overlay
        {
            let _ = window.drop_image(image.clone());
        }
        if let Some(Overlay {
            kind: OverlayKind::Player(player),
            ..
        }) = &self.overlay
        {
            player.stop();
        }
        if let Some(image) = self.player_image.take() {
            let _ = window.drop_image(image);
        }
    }

    /// Pushes the known Matrix names to the voice engine: the overlay of the
    /// memes shows the name of the room, never the LiveKit identifier.
    fn sync_voice_display_names(&self) {
        let mut names = HashMap::new();
        for details in self.details.values() {
            for member in &details.membres {
                let name = member.display_name.trim();
                if !name.is_empty() {
                    names.insert(member.user_id.clone(), name.to_owned());
                }
            }
        }
        // The current voice room comes last: its names win.
        if let Some(details) = self
            .voice
            .room
            .as_deref()
            .and_then(|room| self.details.get(room))
        {
            for member in &details.membres {
                let name = member.display_name.trim();
                if !name.is_empty() {
                    names.insert(member.user_id.clone(), name.to_owned());
                }
            }
        }
        self.backend.voice.set_display_names(names);
    }

    /// The camera opens a dialog: these gestures need the window and are more
    /// than a voice command. Gives back the action when it is not one of them.
    fn camera_action(
        &mut self,
        action: UiAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UiAction> {
        match action {
            UiAction::Camera => self.camera_button_action(window, cx),
            UiAction::CameraDevice(id) => self.select_camera_device(id, window, cx),
            UiAction::CameraActivate => self.activate_camera(window, cx),
            UiAction::CameraRetry => self.retry_camera_preview(window, cx),
            UiAction::CameraModalClose => self.close_camera_modal(window, cx),
            UiAction::CameraEffectsToggle => {
                if let Some(modal) = self.camera_modal.as_mut() {
                    modal.effects_open = !modal.effects_open;
                }
                self.start_camera_effects_poll(window, cx);
                cx.notify();
            }
            UiAction::CameraEffectsOpen => self.open_camera_effects(window, cx),
            UiAction::CameraEffectTab(index) => {
                if let Some(modal) = self.camera_modal.as_mut() {
                    modal.effects_tab = index.min(3);
                }
                cx.notify();
            }
            UiAction::CameraBlurStep(delta) => self.adjust_camera_blur(delta, cx),
            UiAction::CameraEffectsReset => self.reset_camera_effects(cx),
            UiAction::CameraEnlarge(key) => {
                self.camera_expanded = Some(key);
                self.sync_video_view();
                cx.notify();
            }
            UiAction::CameraCloseEnlarged => {
                self.camera_expanded = None;
                self.sync_video_view();
                cx.notify();
            }
            other => return Some(other),
        }
        None
    }

    fn voice_action(&mut self, action: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        if let UiAction::Push(pressed) = &action {
            self.push_shortcut_held = self.preferences.push_to_talk && *pressed;
        }
        let Some(action) = self.camera_action(action, window, cx) else {
            return;
        };
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Layout fixtures exercise the call controls without opening
            // microphones, a Matrix session or a LiveKit connection.
            match action {
                UiAction::JoinVoice(room) => {
                    self.voice.room = Some(room);
                    self.sync_voice_display_names();
                    if self.preferences.join_muted {
                        self.voice.muted = true;
                    }
                }
                UiAction::LeaveVoice => self.voice.room = None,
                UiAction::Mute => self.voice.muted = !self.voice.muted,
                UiAction::Deafen => self.voice.deafened = !self.voice.deafened,
                UiAction::Device(kind, id) => self.select_audio_device(&kind, id),
                UiAction::Push(pressed) if self.preferences.push_to_talk => {
                    self.voice.muted = !pressed
                }
                _ => {}
            }
            return;
        }
        use crate::voice::VoiceCommand;
        let command = match action {
            UiAction::JoinVoice(room) => {
                // New session: the engine starts again without a hidden video
                // (a forced leave does not go through LeaveVoice).
                self.hidden_shares.clear();
                self.voice_kick = None;
                VoiceCommand::Join(room)
            }
            UiAction::LeaveVoice => {
                // The engine forgets the hidden videos when leaving.
                self.hidden_shares.clear();
                VoiceCommand::Leave
            }
            UiAction::CancelVoiceReprise => VoiceCommand::CancelReprise,
            UiAction::Mute => VoiceCommand::Mute(!self.voice.muted),
            UiAction::Deafen => VoiceCommand::Deafen(!self.voice.deafened),
            UiAction::Share => VoiceCommand::Share,
            UiAction::Push(pressed) => VoiceCommand::Push(pressed),
            UiAction::Device(kind, id) => {
                self.select_audio_device(&kind, id);
                VoiceCommand::Devices(self.preferences.clone())
            }
            UiAction::Sound(event) => {
                if !self.preferences.soundboard_enabled {
                    return;
                }
                if let Some(sound) = self.sounds.iter().find(|sound| sound.event_id == event) {
                    VoiceCommand::Sound(sound.clone())
                } else {
                    return;
                }
            }
            UiAction::Meme(event) => {
                if !self.preferences.memeboard_enabled {
                    return;
                }
                if let Some(meme) = self.memes.iter().find(|meme| meme.event_id == event) {
                    VoiceCommand::Meme(meme.clone())
                } else {
                    return;
                }
            }
            _ => return,
        };
        self.backend.voice.dispatch(command);
    }

    fn receive_voice(
        &mut self,
        event: crate::voice::VoiceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::voice::VoiceEvent;
        match event {
            VoiceEvent::State(state) => {
                let room_changed = self.voice.room != state.room;
                if room_changed && self.camera_modal.is_some() {
                    // The engine invalidated the attempt with the session
                    // generation: no stop to send again, only the surface and
                    // its picture are released.
                    self.abandon_camera_modal(window, cx);
                }
                let _ = self.sync_camera_state(&state, window, cx);
                if state.room.is_none() {
                    for (_, image) in self.videos.drain() {
                        let _ = window.drop_image(image);
                    }
                    self.suspended_streams.clear();
                    for (_, handle) in self.popouts.drain().chain(self.pips.drain()) {
                        let _ = handle.update(cx, |view, window, cx| {
                            // Keep the geometry of the PiP before it closes.
                            view.save_geometry(window, cx);
                            window.remove_window();
                        });
                    }
                    // Leaving the voice closes the meeting and forgets its
                    // selection: nothing is left to show.
                    self.meeting = meeting::MeetingState::default();
                    self.meeting_gesture = None;
                }
                let room_changed = self.voice.room != state.room;
                self.voice = *state;
                if room_changed {
                    self.suspended_streams.clear();
                    self.sync_voice_display_names();
                    // The Transcription module starts again on Live and closes
                    // its menu; a change of voice room reuses neither the
                    // detail nor the session of the previous one.
                    self.transcript_ui_room = None;
                    self.transcript_tab_history = false;
                    self.transcript_viewed = None;
                    self.cancel_transcript_end();
                    self.transcript_history.clear();
                    self.transcript_summary_reset();
                    if let Some(room) = self.transcript_voice_room()
                        && !self.preview_mode {
                            self.request_transcript_history(room);
                        }
                }
                self.sync_video_view();
                cx.notify();
            }
            VoiceEvent::CameraDevices(devices) => {
                self.camera_devices = devices;
                self.camera_devices_loading = false;
                let first = self.camera_devices.first().map(|device| device.id.clone());
                let mut reset_image = false;
                if let Some(modal) = self.camera_modal.as_mut() {
                    let known = modal.selected.as_ref().is_some_and(|selected| {
                        self.camera_devices
                            .iter()
                            .any(|device| &device.id == selected)
                    });
                    if !known {
                        modal.selected = first;
                        modal.seq_seen = 0;
                        reset_image = true;
                    }
                }
                if reset_image
                    && let Some(old) = self.camera_image.take() {
                        let _ = window.drop_image(old);
                    }
                cx.notify();
            }
            VoiceEvent::CameraEffectsApplied { version, settings } => {
                let value = serde_json::to_value(settings).unwrap_or_default();
                if self.camera_effects.applied(version, value.clone()) {
                    self.preferences.camera_settings = value;
                    // An intermediate success (a more recent request has
                    // already left) confirms the engine and is persisted, but
                    // must not erase the error of the last request.
                    if version == self.camera_effects.version {
                        self.camera_effects_apply_error = None;
                    }
                    self.persist();
                    #[cfg(debug_assertions)]
                    self.preview_camera_write();
                }
                cx.notify();
            }
            VoiceEvent::CameraEffectsFailed { version, error } => {
                if self.camera_effects.failed(version, error.clone()).is_some() {
                    self.camera_effects_apply_error = Some(error);
                    // nothing is persisted: the last confirmed configuration
                    // stays that of the preferences.
                }
                cx.notify();
            }
            VoiceEvent::CameraEffectsStatus { ready, error } => {
                self.camera_effects_ready = ready;
                self.camera_effects_status_error = error;
                cx.notify();
            }
            VoiceEvent::Frames => {
                for (key, frame) in self.backend.voice.frames.take() {
                    if self.voice.room.is_none() {
                        continue;
                    }
                    // Production: the engine is authoritative on the admission
                    // of a remote frame (suspended stream, replaced track,
                    // removed stream). The local track is not in its catalogue:
                    // the camera guard below governs it. In preview mode, the
                    // synthetic frames of the harness pass.
                    let engine_gate = {
                        #[cfg(debug_assertions)]
                        {
                            self.preview_engine_gate
                        }
                        #[cfg(not(debug_assertions))]
                        {
                            false
                        }
                    };
                    if (!self.preview_mode || engine_gate)
                        && key != crate::camera::PREVIEW_KEY
                        && !self.backend.voice.video_frame_allowed(&key)
                    {
                        continue;
                    }
                    // A camera is only painted when its current track is active
                    // and, for the local track, really published: a late frame
                    // never paints the old picture again in the strip, the
                    // panel or the PiP.
                    if key.starts_with("camera:") && !self.camera_key_admitted(&key) {
                        continue;
                    }
                    // A received frame is the resumption of a suspended stream.
                    self.suspended_streams.remove(&key);
                    if let Some(handle) = self.popouts.get(&key) {
                        let current = frame.clone();
                        if handle
                            .update(cx, |view, window, cx| {
                                view.set_frame(&key, current, window, cx);
                            })
                            .is_err()
                        {
                            self.popouts.remove(&key);
                        }
                    }
                    if let Some(handle) = self.pips.get(&key) {
                        let current = frame.clone();
                        // The PiP does not read the preferences at render: copy
                        // the state of the sound to it at each frame.
                        let muted = self.share_audio(&key).0;
                        if handle
                            .update(cx, |view, window, cx| {
                                view.set_frame(&key, current, window, cx);
                                view.set_share_muted(&key, muted, cx);
                            })
                            .is_err()
                        {
                            self.pips.remove(&key);
                        }
                    }
                    if let Some(old) = self.videos.insert(key, frame) {
                        let _ = window.drop_image(old);
                    }
                }
            }
            VoiceEvent::VideoSuspended(key) => {
                // Network budget: the pixels go, not the stream. The key stays
                // in the catalogue, in the selection and in the PiP; the
                // pictures are destroyed in all the atlases concerned.
                self.suspended_streams.insert(key.clone());
                if let Some(handle) = self.pips.get(&key) {
                    let _ = handle.update(cx, |view, window, cx| {
                        view.clear_frame(&key, window, cx);
                    });
                }
                if let Some(handle) = self.popouts.get(&key) {
                    let _ = handle.update(cx, |view, window, cx| {
                        view.clear_frame(&key, window, cx);
                    });
                }
                if let Some(image) = self.videos.remove(&key) {
                    let _ = window.drop_image(image);
                }
                cx.notify();
            }
            VoiceEvent::RemoveVideo(key) => {
                let was_camera = key.starts_with("camera:");
                self.suspended_streams.remove(&key);
                // End or mute: the stream also leaves the local catalogue until
                // the next snapshot, otherwise a dead tile could be selected
                // until then.
                self.voice.video_streams.retain(|info| info.key != key);
                if self.camera_expanded.as_deref() == Some(key.as_str()) {
                    self.camera_expanded = None;
                }
                if self.fullscreen_share.as_deref() == Some(key.as_str()) {
                    // Real end: the full screen does not stay on a placeholder,
                    // unlike a budget suspension.
                    self.fullscreen_share = None;
                    if window.is_fullscreen() {
                        window.toggle_fullscreen();
                    }
                }
                if let Some(handle) = self.popouts.remove(&key) {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                if let Some(handle) = self.pips.remove(&key) {
                    // Mosaic overlay: the window stays as long as another share
                    // is displayed in it.
                    let _ = handle.update(cx, |view, window, cx| {
                        if view.remove(&key, window, cx) {
                            window.remove_window();
                        }
                    });
                }
                if let Some(image) = self.videos.remove(&key) {
                    let _ = window.drop_image(image);
                }
                if was_camera {
                    // A mute/removal produces no further frame: the strip and
                    // the tile must disappear without waiting for one.
                    cx.notify();
                }
                self.sync_video_view();
            }
            VoiceEvent::Devices(devices) => {
                // The settings also list the cameras; joining a voice room,
                // only the audio.
                match (self.audio_devices.as_object_mut(), devices.as_object()) {
                    (Some(current), Some(update)) => current.extend(update.clone()),
                    _ => self.audio_devices = devices,
                }
                self.relink_audio_devices();
            }
            VoiceEvent::AudioLevel(level) => self.audio_level = level,
            VoiceEvent::MutedSpeak => {
                self.notice = Some((t("settings.mutedSpeakWarning").into(), Instant::now()))
            }
            VoiceEvent::Error(error) => {
                self.set_error(error);
            }
            VoiceEvent::Kicked { room, by, reason } => {
                self.voice_kick = Some((room, kick_label(&by, reason.as_deref())));
            }
            VoiceEvent::Played { event, meme } => {
                let counts = if meme {
                    &mut self.preferences.meme_counts
                } else {
                    &mut self.preferences.sound_counts
                };
                *counts.entry(event).or_default() += 1;
                self.persist();
            }
            VoiceEvent::TranscriptSessionEnded {
                room,
                session,
                ts,
            } => {
                // End published and acknowledged by the voice service: the
                // panel shows the ended state without waiting for the Matrix
                // echo. The echo keeps the same id and replays nothing.
                self.transcript_session_ended_locally(&room, &session, ts);
                cx.notify();
            }
            VoiceEvent::TemoinLocal(temoin) => {
                crate::call_witness::ajouter(&mut self.preferences.call_witnesses, temoin);
                self.persist();
            }
            VoiceEvent::TemoinOublie {
                salon,
                user_id,
                device_id,
            } => {
                if crate::call_witness::oublier(
                    &mut self.preferences.call_witnesses,
                    &salon,
                    &user_id,
                    &device_id,
                ) {
                    self.persist();
                }
            }
        }
    }
}


impl SionApp {
    #[cfg(debug_assertions)]
    fn note_ui_memory(&self, window: &Window) {
        let Some(atlas) = window.image_upload_diagnostics() else {
            return;
        };
        crate::gpu_memory::note_ui(crate::gpu_memory::Ui {
            atlas_textures: atlas.live_textures,
            atlas_texture_bytes: atlas.texture_bytes,
            atlas_tile_bytes: atlas.tile_bytes,
            atlas_tiles: atlas.live_keys,
            chat_images: self.images.len(),
            chat_image_bytes: self.image_budget.bytes() as u64,
            emoji_images: self.emoji_images.len(),
            video_frames: self.videos.len() + self.background_frames.len(),
        });
    }
}

impl Render for SionApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(debug_assertions)]
        let frame_started = Instant::now();
        self.image_budget.next_frame();
        self.emoji_budget.next_frame();
        // `[resources]` record: what the GPUI atlas holds in VRAM and what the
        // picture caches hold in RAM, every 30 s, even when the window does not
        // draw.
        #[cfg(debug_assertions)]
        if crate::gpu_memory::start_ui_watch() {
            cx.spawn_in(window, async move |view, cx| {
                while view
                    .update_in(cx, |this, window, _| this.note_ui_memory(window))
                    .is_ok()
                {
                    cx.background_executor()
                        .timer(Duration::from_secs(30))
                        .await;
                }
            })
            .detach();
        }
        {
            let _span = frame_trace::span("sync_chat_video");
            self.sync_chat_video();
        }
        // A key that disappeared or a departure closes the meeting before
        // painting: no stale tile nor picture survives to the next frame.
        {
            let _span = frame_trace::span("meeting_sync");
            self.meeting_sync(window, cx);
        }
        // Autocompletion of the composer: Enter, Tab, up/down and Escape are
        // bound by the Input in its own context, so dispatched as actions
        // before any element listener. Only an interception at the level of the
        // application reads them earlier, and `stop_propagation` keeps the
        // message from being sent or a line break from being inserted.
        if self.autocomplete_keys.is_none() {
            let view = cx.entity().downgrade();
            self.autocomplete_keys = Some(cx.intercept_keystrokes(
                move |event: &KeystrokeEvent, window, cx| {
                    let handled = view
                        .update(cx, |this, cx| this.autocomplete_key(event, window, cx))
                        .unwrap_or(false);
                    if handled {
                        cx.stop_propagation();
                    }
                },
            ));
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Settings panel: its keys are not volatile from frame to frame,
            // but they must disappear when the panel closes, otherwise a late
            // reading of `preview-layout.json` would believe it is still
            // mounted (the closing check of the camera harness reads exactly
            // this absence).
            let settings_open = self.overlay.as_ref().is_some_and(|overlay| {
                matches!(&overlay.kind, OverlayKind::Page(page) if page.settings_panel())
            });
            // Trace of rectangles: the keys of the volatile surfaces (menus,
            // windows, lists) start from zero at each frame; `record_bounds`
            // writes again those that stay painted.
            self.module_bounds.borrow_mut().retain(|k, _| {
                !k.starts_with("admin-account-")
                    && !k.starts_with("admin-token-")
                    && !k.starts_with("admin-server-room-")
                    && !k.starts_with("admin-room-logo-")
                    && !k.starts_with("admin-room-group-")
                    && k != "admin-rooms-list"
                    && !k.starts_with("admin-delete-")
                    && !k.starts_with("admin-promote-")
                    && !k.starts_with("admin-demote-")
                    && !k.starts_with("pinned-")
                    && !k.starts_with("pin-media-")
                    && !k.starts_with("pin-text-")
                    && !k.starts_with("pin-menu-")
                    && k != "pins-retry"
                    && k != "cancel-reply"
                    && !k.starts_with("video-")
                    // Sound cards of the timeline and controls of the player
                    // window: present as long as they are painted.
                    && !k.starts_with("audio-")
                    && !k.starts_with("player-")
                    // Device lines and verification banner: written again as
                    // long as they are painted, purged otherwise.
                    && !k.starts_with("device-row-")
                    && !k.starts_with("device-current-")
                    && !k.starts_with("device-remove-")
                    && !k.starts_with("verification-")
                    && !k.starts_with("login-qr-")
                    // Directory, requests to join a space and welcome
                    // assistant: mounted with their surface, purged afterwards.
                    && !k.starts_with("directory-")
                    && !k.starts_with("space-knock-")
                    && k != "space-directory"
                    && !k.starts_with("onboarding-")
                    // Sign-in, sign-up and wait for the approval: one screen
                    // replaces the other (pane hidden in a narrow window,
                    // steps), the keys of the previous one disappear.
                    && !k.starts_with("login-")
                    && !k.starts_with("register-")
                    && !k.starts_with("pending-")
                    && k != "login"
                    && k != "registration"
                    // Prompt of an empty banner / hover veil: one replaces the
                    // other when a banner is set.
                    && !k.starts_with("account-banner-")
                    && k != "dialog"
                    // Picture lightbox: all its probes are volatile and must
                    // disappear as soon as the veil closes.
                    && !k.starts_with("viewer-")
                    // Cropping editor: only mounted at the opening, its
                    // controls must disappear from the file afterwards.
                    && !k.starts_with("crop-")
                    && !k.starts_with("image-cropper")
                    // Camera dialog: controls mounted/unmounted with it.
                    && !k.starts_with("camera-")
                    // Share controls (volume, tabs, full screen): written again
                    // as long as they are mounted, purged otherwise.
                    && !k.starts_with("share-")
                    && !k.starts_with("meeting-")
                    // Inline Voice form: its surface probes and controls are
                    // persistent as long as it is open. A frame that does not
                    // repaint the form must not make them disappear (false
                    // negative of the harness); the closings and changes of
                    // model go through `voice_panel_purger_sondes*`. Only the
                    // volatile state lines are purged at each frame.
                    && k != "voice-reason"
                    && k != "voice-error"
                    && k != "global-error"
                    && k != "error-message"
                    && k != "dismiss-error"
                    && k != "error-banner-witness"
                    && !k.starts_with("setting-share-")
                    && !k.starts_with("settings-share-")
                    // Closed Settings panel: its controls are no longer
                    // painted, their old rectangles must not stay.
                    && (settings_open || !k.starts_with("settings-"))
                    // ⋯ button of the header: only mounted for a manager or
                    // during a share, purged otherwise.
                    && k != "room-settings"
                    // Menu and window of a room: written again as long as they
                    // are mounted, purged as soon as they close.
                    && !k.starts_with("room-menu")
                    && !k.starts_with("roomdlg-")
                    // Room lines: written again as long as they are painted,
                    // purged otherwise (a room that was left must not stay in
                    // the trace of the rectangles).
                    && !k.starts_with("channel-row-")
                    && !k.starts_with("compact-room-")
                    // Home button and its "+": only present as long as there
                    // are rooms outside any space.
                    && !matches!(
                        k.as_str(),
                        "home" | "home-selected" | "home-badge" | "home-discover" | "compact-discover"
                    )
                    && k != "room-avatar"
                    && k != "room-avatar-badge"
                    && !k.starts_with("clean-dms")
                    // Title and counter of a module: written at each frame as
                    // long as the card is mounted, purged otherwise.
                    && !k.starts_with("panel-title-")
                    && !k.starts_with("panel-count-")
                    && !k.starts_with("panel-menu-")
                    && !k.starts_with("panel-close-")
                    && !k.starts_with("panel-header-")
                    // Drag preview: destination rectangle and 230 px card, gone
                    // as soon as the gesture stops.
                    && k != "drop-preview"
                    && k != "drag-card"
                    && !k.starts_with("pending-file")
                    && !k.starts_with("remove-attachment-")
                    && !k.starts_with("retry-attachment-")
                    && !k.starts_with("draft-thumbnail-")
                    && !k.starts_with("draft-meta-")
                    && !k.starts_with("message-preview-")
                    // Context menu of a space: only a few keys, and it
                    // disappears without a dedicated action.
                    && !k.starts_with("space-menu")
                    // "Choose rooms": lines and badges written again as long as
                    // the window is painted, purged as soon as it closes.
                    && !k.starts_with("choose-")
                    // List of mentions/emojis of the composer: created again at
                    // each frame where it is painted, missing otherwise.
                    && !k.starts_with("autocomplete-")
                    // Poll form: a removed line disappears from the form, so
                    // its trace must disappear too, otherwise `answers()` of
                    // the harness would keep counting the deleted line.
                    && k != "poll-dialog"
                    && k != "poll-question"
                    && !k.starts_with("poll-answer-field-")
                    && !k.starts_with("poll-emoji-")
                    && !k.starts_with("poll-remove-")
                    && k != "poll-add-answer"
                    && !k.starts_with("poll-flag-")
                    && !k.starts_with("poll-deadline")
                    && k != "poll-ends"
                    && k != "poll-submit"
            });
        }
        self.prepare_inline_frame(window, cx);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_render_count += 1;
            let _ = std::fs::write(
                self.backend.directory.join("preview-frame-count"),
                self.preview_render_count.to_string(),
            );
        }
        self.background_seen.clear();
        let audio_settings = matches!(
            self.overlay.as_ref().map(|o| &o.kind),
            Some(OverlayKind::Page(Page::Audio))
        );
        if audio_settings != self.audio_settings_active {
            self.audio_settings_active = audio_settings;
            self.audio_level = 0.;
            if !self.preview_mode {
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::AudioSettings(audio_settings));
            }
        }
        if !cx.has_active_drag() {
            self.drop_target = None;
            self.drop_paths = false;
        }
        let connected = connection_banner::affiche_espace(
            &self.connection,
            self.session_ouverte,
            self.compte().is_some(),
        );
        if !connected {
            self.emoji_picker = None;
        }
        let content = if connected && !self.login.holds_screen() {
            // Fade on arrival: a resumed session does not "jump" from the
            // opening screen (or the form) to the complete workspace.
            div()
                .size_full()
                .child(self.render_workspace(window, cx))
                .with_animation(
                    "workspace-arrival",
                    Animation::new(Duration::from_millis(220)).with_easing(ease_in_out),
                    |workspace, delta| workspace.opacity(delta),
                )
                .into_any_element()
        } else if !connected && self.restoring && self.saved_session {
            self.render_session_opening()
        } else {
            self.render_login(window, cx)
        };
        let mut root = div()
            .id("sion")
            .key_context("Sion")
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    // A click elsewhere closes the menu of the space.
                    if this.space_menu.take().is_some() {
                        cx.notify();
                    }
                    this.admin_outside(event.position, cx)
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.inline_pointer(event.position, window, cx);
                this.update_hover_pointer(event.position, cx);
                this.resize_move(event, window, cx);
                this.move_share(event, window, cx);
                this.move_meeting(event, window, cx);
                this.image_pan_move(event.position, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.inline_release(window, cx);
                    this.image_pan_release(window, cx);
                    let resized = this.resizing.take().is_some();
                    // The release position is applied before the gesture ends:
                    // the moves of the last frame are coalesced, so lost
                    // otherwise.
                    let shared = this.release_share(event.position, window, cx);
                    this.release_meeting(event.position, window, cx);
                    if resized || shared {
                        this.persist();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.inline_release(window, cx);
                    this.image_pan_release(window, cx);
                    let resized = this.resizing.take().is_some();
                    let shared = this.release_share(event.position, window, cx);
                    this.release_meeting(event.position, window, cx);
                    if resized || shared {
                        this.persist();
                    }
                }),
            )
            .size_full()
            .relative()
            .on_drag_move::<ExternalPaths>(cx.listener(
                |this, event: &DragMoveEvent<ExternalPaths>, _, cx| this.drag_paths_move(event, cx),
            ))
            .font_family(theme::body_font(&self.preferences))
            .line_height(relative(1.5))
            .text_size(px(self.preferences.font_size))
            .bg(self.palette.background)
            .text_color(self.palette.text)
            .on_action(cx.listener(|this, _: &CloseOverlay, window, cx| {
                // Escape while a key is being captured: only cancels the
                // capture (the binding comes before `capture_key_down`).
                if this.cancel_key_capture() {
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.update_notes_open() {
                    // The update notes are painted above everything.
                    this.close_update_notes();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.downloads.open {
                    // The download centre closes first.
                    this.close_downloads();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.camera_modal.is_some() {
                    // Escape closes the private preview before any other
                    // surface.
                    this.close_camera_modal(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if this.camera_expanded.take().is_some() {
                    // The enlargement of a camera closes before the panel, the
                    // full screen or the next dialog.
                    this.sync_video_view();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.meeting.mode == meeting::MeetingMode::Internal {
                    // Escape closes the meeting card, then gives the streams
                    // back to the chat.
                    this.meeting_close(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if cx.stop_active_drag(window) {
                    this.drop_target = None;
                    cx.notify();
                } else if this.transcript_summary_open() {
                    // Escape closes the card of the summary (and cancels a
                    // generation in flight) before the ⋯ menu and the focused
                    // module.
                    this.transcript_summary_close(cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if this.transcript_end_confirm {
                    // Escape first closes the floating ⋯ menu, before the
                    // focused module or the full screen.
                    this.cancel_transcript_end();
                    cx.notify();
                    cx.stop_propagation();
                } else if this.board_library.is_some() && this.fullscreen_share.is_none() {
                    this.act(UiAction::Close, window, cx);
                    cx.stop_propagation();
                } else if let Some(panel) = this.focused_panel(window) {
                    // Escape closes the module whose cross has the focus. GPUI
                    // resolves the shortcuts before the element listeners: this
                    // global binding must therefore give way, not an
                    // `on_key_down` of the card. Without a focused module,
                    // Escape keeps its usual role (drag, full screen, dialog).
                    this.act(UiAction::Panel(panel), window, cx);
                    cx.stop_propagation();
                } else if let Some(key) = this.fullscreen_share.take() {
                    this.backend.voice.net.lock_or_recover().remove(&key);
                    // Guard: only leave the full screen when the window is still
                    // in it. Without this, when the overlay was already closed
                    // by a click (which calls toggle_fullscreen itself), a next
                    // Escape would put the window in full screen AGAIN.
                    if window.is_fullscreen() {
                        window.toggle_fullscreen();
                    }
                    this.sync_video_view();
                    cx.notify();
                } else if window.is_fullscreen() {
                    // Window in full screen without a share overlay: leave it
                    // all the same (full screen of an inline player, for
                    // example).
                    window.toggle_fullscreen();
                    cx.notify();
                } else {
                    this.act(UiAction::Close, window, cx);
                }
            }))
            .capture_action(
                cx.listener(|this, _: &gpui_component::input::Paste, window, cx| {
                    if this.paste_attachment(window, cx) {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                if !this.capture_reserved("ctrl-b", cx) {
                    this.act(UiAction::Sidebar, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                if !this.capture_reserved("ctrl-,", cx) {
                    this.act(UiAction::Page(Page::Appearance), window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if !this.capture_reserved("ctrl-k", cx) {
                    this.search.update(cx, |input, cx| input.focus(window, cx))
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleMute, window, cx| {
                if !this.shortcuts_active {
                    this.act(UiAction::Mute, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleDeafen, window, cx| {
                if !this.shortcuts_active {
                    this.act(UiAction::Deafen, window, cx);
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if this.board_shortcut_capture.is_some()
                    && this.capture_board_key(key, cx.platform_info().os) {
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                if let Some(kind) = this.recording_shortcut {
                    if matches!(
                        key.key.as_str(),
                        "control"
                            | "ctrl"
                            | "alt"
                            | "shift"
                            | "super"
                            | "cmd"
                            | "meta"
                            | "fn"
                            | "altgr"
                            | ""
                    ) {
                        return;
                    }
                    if key.key == "escape" {
                        this.recording_shortcut = None;
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    let valid = key.modifiers.control
                        || key.modifiers.alt
                        || key.modifiers.platform
                        || key.key.starts_with('f') && key.key[1..].parse::<u8>().is_ok();
                    if !valid {
                        return;
                    }
                    let value = key.unparse(cx.platform_info().os);
                    // Voice, board toggles, sounds and memes: a key only serves
                    // once (board_shortcuts.rs).
                    let conflict = board_shortcuts::fixed_conflict(&this.preferences, key, kind);
                    if conflict || board_shortcuts::RESERVED.contains(&value.as_str()) {
                        this.set_error(
                            t("gpui.ui.this_combination_is_already_in_use_choose_another_key")
                                .into(),
                        );
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    this.error = None;
                    match kind {
                        "mute" => this.preferences.mute_shortcut = value,
                        "deafen" => this.preferences.deafen_shortcut = value,
                        "toggle-sound" => this.preferences.soundboard_shortcut = value,
                        "toggle-meme" => this.preferences.memeboard_shortcut = value,
                        _ => this.preferences.push_shortcut = value,
                    }
                    this.recording_shortcut = None;
                    this.persist();
                    if !this.preview_mode {
                        this.backend
                            .dispatch(Action::Shortcuts(Box::new(this.preferences.clone())));
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.is_held {
                    return;
                }
                // Preview dialog: Tab never leaves the window and no key
                // activates a control by default. Escape cancels.
                if this.camera_modal.is_some()
                    && matches!(key.key.as_str(), "tab" | "escape")
                {
                    if key.key == "escape" {
                        this.close_camera_modal(window, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if this
                    .image_gallery
                    .as_ref()
                    .is_some_and(|gallery| gallery.images.len() > 1)
                    && !key.modifiers.control
                    && !key.modifiers.alt
                    && !key.modifiers.platform
                    && this
                        .overlay
                        .as_ref()
                        .is_none_or(|o| matches!(o.kind, OverlayKind::Image { .. }))
                    && this
                        .overlay
                        .as_ref()
                        .is_none_or(|o| o.data["zoomed"] != true)
                    && matches!(key.key.as_str(), "left" | "right")
                {
                    this.act(
                        UiAction::ImageNavigate(if key.key == "left" { -1 } else { 1 }),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                    return;
                }
                // Player window: the keys of the player of the timeline.
                if this
                    .overlay
                    .as_ref()
                    .is_some_and(|o| matches!(o.kind, OverlayKind::Player(_)))
                    && !key.modifiers.control
                    && !key.modifiers.alt
                    && !key.modifiers.platform
                {
                    let action = match key.key.as_str() {
                        "space" | " " => Some(UiAction::PlayerPause),
                        "m" => Some(UiAction::InlineMute),
                        "up" => Some(UiAction::InlineVolume(this.preferences.video_volume + 0.1)),
                        "down" => Some(UiAction::InlineVolume(this.preferences.video_volume - 0.1)),
                        "left" => Some(UiAction::PlayerSeek(-5000)),
                        "right" => Some(UiAction::PlayerSeek(5000)),
                        _ => None,
                    };
                    if let Some(action) = action {
                        this.act(action, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                // Trimmer (sounds, memes, video of the chat): its keys when no
                // field has the focus (a name can always be typed).
                if this.import_trim.is_some()
                    && this.focus.is_focused(window)
                    && !key.modifiers.control
                    && !key.modifiers.alt
                    && !key.modifiers.platform
                    && this.overlay.as_ref().is_some_and(|o| {
                        matches!(
                            o.kind,
                            OverlayKind::ChatVideo
                                | OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
                        )
                    })
                {
                    let fast = key.modifiers.shift;
                    let action = match key.key.as_str() {
                        "space" | " " => Some(UiAction::ImportTrimPlay),
                        "i" => Some(UiAction::ImportTrimFixStart),
                        "o" => Some(UiAction::ImportTrimFixEnd),
                        "left" => Some(UiAction::ImportTrimNudge(if fast { -10 } else { -1 })),
                        "right" => Some(UiAction::ImportTrimNudge(if fast { 10 } else { 1 })),
                        "+" | "=" | "plus" => Some(UiAction::ImportTrimZoom(1)),
                        "-" | "minus" => Some(UiAction::ImportTrimZoom(-1)),
                        "0" => Some(UiAction::ImportTrimZoom(0)),
                        _ => None,
                    };
                    if let Some(action) = action {
                        this.act(action, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                if this.inline.is_some()
                    && this.focus.is_focused(window)
                    && !key.modifiers.control
                    && !key.modifiers.alt
                    && !key.modifiers.platform
                {
                    let action = match key.key.as_str() {
                        "space" | " " => Some(UiAction::InlinePause),
                        "f" => Some(UiAction::InlineFullscreen),
                        "m" => Some(UiAction::InlineMute),
                        "up" => Some(UiAction::InlineVolume(this.preferences.video_volume + 0.1)),
                        "down" => Some(UiAction::InlineVolume(this.preferences.video_volume - 0.1)),
                        "left" | "right" => this
                            .inline
                            .as_ref()
                            .and_then(|p| p.player.as_ref())
                            .map(|p| {
                                UiAction::InlineSeek(if key.key == "left" {
                                    p.position_ms().saturating_sub(5000)
                                } else {
                                    p.position_ms().saturating_add(5000)
                                })
                            }),
                        _ => None,
                    };
                    if let Some(action) = action {
                        this.act(action, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                if !this.shortcuts_active {
                    if crate::shortcuts::matches(key, &this.preferences.mute_shortcut) {
                        this.act(UiAction::Mute, window, cx);
                        cx.stop_propagation();
                    } else if crate::shortcuts::matches(key, &this.preferences.deafen_shortcut) {
                        this.act(UiAction::Deafen, window, cx);
                        cx.stop_propagation();
                    } else if crate::shortcuts::matches(key, &this.preferences.push_shortcut) {
                        this.act(UiAction::Push(true), window, cx);
                        cx.stop_propagation();
                    }
                }
                // Sounds, memes and toggles: through the window without global
                // shortcuts, or when the system refused this very key.
                if let Some(action) = this.window_board_shortcut(key)
                    && (!this.shortcuts_active || this.refused_shortcuts.contains(&action))
                {
                    this.run_board_shortcut(&action, window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_key_up(cx.listener(|this, event: &KeyUpEvent, window, cx| {
                if !this.shortcuts_active
                    && this.push_shortcut_held
                    && crate::shortcuts::parse(&this.preferences.push_shortcut)
                        .is_some_and(|key| key.key.eq_ignore_ascii_case(&event.keystroke.key))
                {
                    this.act(UiAction::Push(false), window, cx);
                }
            }))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    if !this.shortcuts_active
                        && this.push_shortcut_held
                        && !crate::shortcuts::required_modifiers_held(
                            event.modifiers,
                            &this.preferences.push_shortcut,
                        )
                    {
                        this.act(UiAction::Push(false), window, cx);
                    }
                }),
            )
            .child(content);
        // Administration window: under the forms (room creation,
        // confirmations), which open over it.
        if self.admin.open {
            root = root.child(self.render_admin_window(window, cx));
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            root = root
                .on_action(cx.listener(|this, _: &PreviewHistory, window, cx| {
                    this.preview_history(window, cx)
                }))
                .on_action(
                    cx.listener(|this, _: &PreviewBackgroundTraffic, window, cx| {
                        this.preview_background_traffic(window, cx)
                    }),
                )
                .on_action(cx.listener(|this, _: &PreviewAlbumAppend, window, cx| {
                    this.preview_album_change("append", window, cx)
                }))
                .on_action(cx.listener(|this, _: &PreviewAlbumEdit, window, cx| {
                    this.preview_album_change("edit", window, cx)
                }))
                .on_action(cx.listener(|this, _: &PreviewAlbumRemove, window, cx| {
                    this.preview_album_change("remove", window, cx)
                }))
                .on_action(cx.listener(|this, _: &PreviewAlbumJump, window, cx| {
                    this.preview_album_change("jump", window, cx)
                }));
        }
        if let Some(page) = self.overlay.as_ref().and_then(|o| {
            if let OverlayKind::Page(page) = &o.kind {
                page.account_panel().then(|| page.clone())
            } else {
                None
            }
        }) {
            root = root.child(self.render_account_popup(page, window, cx));
        } else if self.image_gallery.is_some() || self.overlay.is_some() {
            root = root.child(self.render_overlay(window, cx));
        }
        // State banner: above all the content, never clickable.
        root = root.child(self.render_connection_banner());
        // Painted after the Account panel: a verification request must never be
        // hidden by the very panel it comes to warn about.
        root = root.child(self.render_verification_banner(window, cx));
        root = root.child(self.render_downloads_panel(window, cx));
        // Under the menus and the dialogs painted afterwards: the bubble never
        // hides what has just been opened.
        root = root.child(self.render_update_bubble(window, cx));
        root = root.child(self.render_pending_link_notice(window, cx));
        root = root.child(self.render_voice_hover(window, cx));
        {
            root = root.child(self.render_share_fullscreen(cx));
            root = root.child(self.render_camera_expanded(cx));
            let viewport = window.viewport_size();
            root = root.child({
                let _span = frame_trace::span("meeting_card");
                self.render_meeting_internal(
                    (f32::from(viewport.width), f32::from(viewport.height)),
                    cx,
                )
            });
            root = root.child({
                let _span = frame_trace::span("meeting_controller");
                self.render_meeting_controller(cx)
            });
        }
        root = root.child(self.render_inline_floating(window, cx));
        root = root.child(self.render_member_menu(window, cx));
        root = root.child(self.render_message_menu(window, cx));
        root = root.child(self.render_transcript_summary(window, cx));
        root = root.child(self.render_default_channel_menu(window, cx));
        root = root.child(self.render_threads_menu(window, cx));
        root = root.child(self.render_emoji_picker(window, cx));
        root = root.child(self.render_update_notes(window, cx));
        root = root.child(self.render_board_shortcut_dialog(window, cx));
        if self.preview_mode && self.preview_label {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .px_2()
                    .py_1()
                    .bg(rgb(0x674829))
                    .text_color(rgb(0xffffff))
                    .text_xs()
                    .child(t("gpui.ui.preview_sample_data")),
            );
        }
        #[cfg(debug_assertions)]
        if self.preview_mode && self.error.is_some() {
            // Interactive witness under the card: proves that no click goes
            // through to a hitbox placed below.
            root = root.child(self.render_error_witness(window));
        }
        if self.error.is_some() {
            root = root.child(self.render_error_banner(window, cx));
        } else if let Some((message, since)) = self.notice.clone() {
            let left = Duration::from_secs(5).saturating_sub(since.elapsed());
            if !left.is_zero() {
                // Without a repaint at its end, the notice would stay displayed
                // until the next event of the interface.
                if self.notice_repaint != Some(since) {
                    self.notice_repaint = Some(since);
                    cx.spawn(async move |view, cx| {
                        cx.background_executor().timer(left).await;
                        let _ = view.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                }
                root = root.child(
                    div()
                        .absolute()
                        .bottom_4()
                        .left_4()
                        .p_3()
                        .rounded_lg()
                        .bg(self.palette.card)
                        .border_1()
                        .border_color(self.palette.border)
                        .child(message),
                );
            }
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let fields: serde_json::Map<String, Value> = self
                .overlay
                .as_ref()
                .map(|o| {
                    o.fields
                        .iter()
                        .map(|f| (f.key.into(), json!(f.input.value(cx).to_string())))
                        .collect()
                })
                .unwrap_or_default();
            let (muted, deafened) = (self.voice.muted, self.voice.deafened);
            // Outside the giant macro: adding fields to it exceeded the
            // recursion limit of `json!` at compile time.
            let gallery_status = self.image_gallery.as_ref().map(|g| json!({
                "index":g.index,
                "count":g.images.len(),
                "room":g.room,
                "event":g.current_event(),
                "name":g.current_name(),
                "zoomed":self.overlay.as_ref().is_some_and(|o|o.data["zoomed"]==true),
            }));
            let blocking_overlay = self.blocking_overlay();
            let mut interactions=json!({
                "hover":self.hovered_voice.as_ref().map(|(id,_)|id),"recording":self.recording_shortcut,"fields":fields,
                "member_menu":self.member_menu.as_ref().map(|menu| json!({"user":menu.user,"room":menu.room})),
                "muted":muted,"deafened":deafened,
                "composer":self.composer.read(cx).value().to_string(),
                "attachments":self.composer_files_status(),
                "frame":self.preview_render_count,
                "reply":self.reply,"edit":self.edit,"composer_target":self.pin_ui.composer_target,
                "audio_settings_active":self.audio_settings_active,
                "advanced":self.overlay.as_ref().filter(|o|matches!(o.kind,OverlayKind::Page(Page::About))).map(|o|json!({"data":o.data,"busy":o.request.is_some(),"error":o.error,"progress":o.success,"flags":o.flags,"ytdlp_state":advanced_settings::ytdlp_state(&o.data["tools"]["yt-dlp"]).as_str()})),
                "background_ticks":self.preview_background_ticks,"texture_reuses":self.preview_texture_reuses,
                "background_frames":self.background_frames.len(),
                "inline":self.inline_status(),
                "message_preview":self.overlay.as_ref().filter(|o|matches!(o.kind,OverlayKind::MessagePreview(_))).map(|o|json!({
                    "room":o.room,"event":o.target,"request":o.request,"error":o.error,
                    "ready":matches!(o.kind,OverlayKind::MessagePreview(Some(_))),
                })),
                "highlight":self.pin_ui.highlight.as_ref().map(|(event,_)|event),
                "pin_count":self.preferences.active_room.as_ref().and_then(|r|self.pins.get(r)).map(|r|r.len()),
                "gallery":gallery_status,
                "image_viewer":self.overlay.as_ref().and_then(|o|match &o.kind {
                    OverlayKind::Image{image,name}=>Some(json!({"name":name,"target":o.target,"width":u32::from(image.size(0).width),"height":u32::from(image.size(0).height)})),
                    _=>None,
                }),
                "server_admin":self.server_admin(),"admin_room":self.admin_room(),
                "admin_open":self.admin.open,"admin_state":self.admin_status(),
                "model_delete":self.overlay.as_ref().map(|o|o.data["model_delete"].clone()),
                "native_video":self.background_players.values().any(|p|p.native_decoding()),"window_active":window.is_window_active(),
                "emoji_decodes":self.emoji_decode_count,"emoji_cache_count":self.emoji_images.len(),"emoji_cache_bytes":self.emoji_budget.bytes(),
                "picker":self.emoji_picker.as_ref().map(|p| json!({
                    "target":match &p.target { EmojiTarget::Composer=>"composer",EmojiTarget::BoardField=>"board",_=>"reaction" },
                    "reaction":match &p.target { EmojiTarget::Reaction{room,event}=>json!({"room":room,"event":event}),_=>Value::Null },
                    "group":p.group,"gif":p.gif,"matches":p.matches.len(),"gifs":p.gifs.len(),
                })),
            });
            // Field added outside the macro: one more field in the giant
            // `json!` exceeded the recursion limit of the crate.
            interactions["blocking_overlay"] = json!(blocking_overlay);
            // Animated background: presentation of the window and pause that
            // follows from it.
            interactions["window_visible"] = json!(window.is_visible());
            interactions["backgrounds_paused"] =
                json!(self.background_players.values().any(|p| p.paused()));
            // Settings window: displayed section and loaded page (null when the
            // window is closed), for the harnesses.
            interactions["settings"] = json!(self.overlay.as_ref().and_then(|o| match &o.kind {
                OverlayKind::Page(page) if page.settings_panel() => Some(json!({
                    "section": self.settings_section.id(),
                    "page": format!("{page:?}"),
                })),
                _ => None,
            }));
            // Form field that has the focus: the harness checks that a gesture
            // brings the input to the right place.
            interactions["focused_field"] = json!(self.overlay.as_ref().and_then(|o| {
                o.fields
                    .iter()
                    .find(|f| f.input.focus_handle(cx).is_focused(window))
                    .map(|f| f.key)
            }));
            // State of "Copy the picture": the harness checks the confirmation
            // matched to its request, then its return after 1.5 s.
            interactions["image_copy"] = json!(self
                .image_copy
                .as_ref()
                .map(|(request, url, done)| json!({"request": request, "url": url, "done": done})));
            interactions["popup"] = self.popup_status();
            interactions["error"] = json!(self.error);
            interactions["login"] = self.login.status();
            interactions["login_fields"] = self.login_fields_status(cx);
            interactions["register"] = json!(self.register);
            // Autocompletion of the composer: query, active entry and displayed
            // list, so that the harness judges the filtering and the insertion.
            interactions["autocomplete"]=self.autocomplete.query.as_ref().map(|query| json!({
                "kind":match query.kind { autocomplete::Kind::Mention=>"mention",autocomplete::Kind::Emoji=>"emoji" },
                "query":query.text,"index":self.autocomplete.index,
                "items":self.autocomplete.items.iter().map(|item| match item {
                    autocomplete::Item::Member{user_id,display_name,..}=>json!({"name":display_name,"id":user_id}),
                    autocomplete::Item::Emoji{shortcode,emoji}=>json!({"shortcode":shortcode,"emoji":emoji}),
                }).collect::<Vec<_>>(),
            })).unwrap_or(Value::Null);
            interactions["video_import"] = self.chat_video_status(window, cx);
            interactions["trim"] = self.import_trim_status(cx);
            interactions["share_options"] = self.share_options_status();
            interactions["space"] = self
                .space_dialog
                .as_ref()
                .map(|d| {
                    json!({
                        "space":d.space,"tab":d.tab.id(),"gestion":d.gestion(),"busy":d.busy,
                        "pending":d.pending.len(),"status":d.status,
                        "overview":d.overview.is_some(),"rooms":d.rooms.is_some(),
                        "library":d.library.is_some(),"conservation":d.conservation.is_some(),
                    })
                })
                .unwrap_or(Value::Null);
            interactions["add_space"] = self
                .add_space
                .as_ref()
                .map(|dialog| dialog.status(cx))
                .unwrap_or(Value::Null);
            interactions["directory"] = self
                .directory
                .as_ref()
                .map(|directory| directory.status(cx))
                .unwrap_or(Value::Null);
            interactions["knocked"] = json!(self.preferences.knocked);
            interactions["board_shortcuts"] = json!({
                "list": self.preferences.board_shortcuts,
                "soundboard": self.preferences.soundboard_shortcut,
                "memeboard": self.preferences.memeboard_shortcut,
                "soundboard_enabled": self.preferences.soundboard_enabled,
                "memeboard_enabled": self.preferences.memeboard_enabled,
                "capture": self.board_shortcut_capture.as_ref().map(|capture| json!({
                    "meme": capture.meme,
                    "id": capture.id,
                    "key": capture.key,
                    "issue": capture.issue.as_ref().map(|issue| format!("{issue:?}")),
                })),
                "log": self.preview_board_shortcut_log,
            });
            if let Some(lib) = &self.board_library {
                let i = lib.search_index();
                interactions["board_library"] = json!({
                    "query": self.board_search[i].read(cx).value().to_string(),
                    "row": self.board_lists[i].logical_scroll_top().item_ix,
                    "top": self.board_top[i],
                });
            }
            interactions["onboarding"] = self.onboarding_status(cx);
            interactions["threads"] = json!({
                "view": self.preferences.threads_view,
                "open": self.open_thread_root(),
                "menu": self.thread_panel.menu,
                "composer": self.composer.read(cx).value().to_string(),
                "placeholder": self.composer_placeholder(),
                "pending": self.pending.iter().filter(|p| p.thread.is_some()).map(|p| json!({
                    "thread": p.thread,
                    "reply": p.reply,
                    "text": p.text,
                })).collect::<Vec<_>>(),
                "filter": format!("{:?}", self.thread_panel.filter),
                "drafts": self.thread_panel.drafts,
                "room_news": self.open_thread_root().map(|root| self.room_news(root)),
                "markers": self.preferences.thread_read_markers,
                "follow": self.preferences.thread_follow,
                "unread": self.followed_threads_unread(),
                "rows": self.listed_threads().into_iter().map(|(entry, activity)| json!({
                    "root": entry.root_id,
                    "followed": activity.followed,
                    "unread": activity.unread,
                    "mention": activity.mention,
                })).collect::<Vec<_>>(),
            });
            interactions["account"] = json!({
                "avatar_uploading": self.avatar_uploading,
                "name_saving": self.name_saving,
                "banner_uploading": self.banner_uploading,
                "notice": self.account_notice.as_ref().map(|(ok,text)|json!({"ok":ok,"text":text})),
                "login_qr": self.overlay.as_ref().filter(|o|matches!(o.kind,OverlayKind::Form(FormKind::LoginQr))).map(|o|json!({
                    "request": o.request,
                    "qr": o.data["qr"] == true,
                    "expires_at": o.data["expires_at"],
                    "connected": self.login_qr_connected,
                    "password_kept": self.login_qr_password.is_some(),
                    "error": o.error,
                })),
                "trust": self.trust.as_ref().map(|trust|json!({"step":trust.etape,"emojis":trust.emojis.len()})),
                "verification_expanded": self.verification_expanded,
                "verification_dismissed": self.verification_dismissed,
            });
            // Occlusion probes: the wheel over a modal window must move its own
            // content, never the timeline or the list behind.
            // `check-gpui-modals.py` compares these offsets.
            let sonde = |cle: &str| {
                self.scrolls.borrow().get(cle).map(|handle| {
                    json!({
                        "offset": f32::from(handle.offset().y),
                        "max": f32::from(handle.max_offset().y),
                    })
                })
            };
            let chat = self.list.logical_scroll_top();
            interactions["scroll"] = json!({
                "chat_top": chat.item_ix,
                "chat_offset": f32::from(chat.offset_in_item),
                "viewer": [f32::from(self.image_viewer_scroll.offset().x), f32::from(self.image_viewer_scroll.offset().y)],
                "overlay": sonde("overlay-content"),
                "account": sonde("account-scroll"),
            });
            // Invitation links (incoming_links.rs): the current place, what is
            // waiting, and the joined rooms and spaces that the harness
            // targets.
            interactions["links"] = json!({
                "pending": self.incoming_links.pending.as_ref().map(|pending| pending.link.clone()),
                "active_room": self.preferences.active_room,
                "active_space": self.preferences.active_space,
                "discover": matches!(self.overlay.as_ref().map(|o| &o.kind), Some(OverlayKind::Page(Page::Discover))),
                "address": self.directory.as_ref().map(|d| d.address.read(cx).value().to_string()),
                "joined_rooms": self.rooms.iter().filter(|r| r.membership == "join" && !r.is_space && !r.is_dm).map(|r| r.id.clone()).collect::<Vec<_>>(),
                "joined_spaces": self.rooms.iter().filter(|r| r.membership == "join" && r.is_space).map(|r| r.id.clone()).collect::<Vec<_>>(),
            });
            let _ = std::fs::write(
                self.backend.directory.join("preview-interactions.json"),
                interactions.to_string(),
            );
            self.preview_transcript_write();
        }
        self.collect_backgrounds(window);
        // Context menu of a space: painted at the root and last, otherwise the
        // rail crops it and it goes behind the columns.
        if let Some((espace, position)) = self.space_menu.clone() {
            let fenetre = window.viewport_size();
            root = root.child(gpui::deferred(
                self.render_space_menu(&espace, position, fenetre, cx),
            ));
        }
        // Context menu of a room: same root, otherwise the rail crops it.
        if let Some((salon, position)) = self.room_menu.clone() {
            let fenetre = window.viewport_size();
            root = root.child(gpui::deferred(
                self.render_room_menu(&salon, position, fenetre, cx),
            ));
        }
        // "Choose rooms", opened from the Rooms tab.
        if let Some(espace) = self.space_browse.clone() {
            let p = self.palette;
            let corps = self.render_choose_rooms(&espace, cx);
            let titre = t("gpui.ui.choose_rooms");
            let espace_nom = self
                .rooms
                .iter()
                .find(|r| r.id == espace)
                .map(|r| r.name.clone())
                .unwrap_or_default();
            let espace_icon = self
                .rooms
                .iter()
                .find(|r| r.id == espace)
                .and_then(|r| r.icon.clone());
            root = root.child(gpui::deferred(
                self.modal_backdrop(
                    "space-dialog-scrim",
                    gpui::rgba(0x000000aa),
                    Some(|this, _, _| {
                        this.space_browse = None;
                        this.space_rooms = None;
                    }),
                    cx,
                )
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("space-browse-dialog")
                        .relative()
                        .child(self.record_bounds("choose-dialog"))
                        .w(px(640.))
                        .h(px(730.))
                        .rounded(px(16.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.card)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        // A click in the window must not close it.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        // Stop the propagation of the scroll so that it does not
                        // affect the content behind (the chat).
                        .on_scroll(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .px(px(16.))
                                .py(px(14.))
                                // Icon of the space: 36 px tile.
                                .child(
                                    self.logo_frame(36.)
                                        .child(self.bare_tile(
                                            espace_icon.as_deref(),
                                            &espace_nom,
                                            36.,
                                            false,
                                        )),
                                )
                                // Title + name of the space as a subtitle.
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .text_size(px(15.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(p.text)
                                                .text_ellipsis()
                                                .child(titre),
                                        )
                                        .when(!espace_nom.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.muted)
                                                    .text_ellipsis()
                                                    .child(espace_nom),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .id("space-dialog-close")
                                        .size(px(32.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(10.))
                                        .text_color(p.muted)
                                        .hover(|d| {
                                            d.bg(p.high).text_color(p.accent).cursor_pointer()
                                        })
                                        .child(Icon::new(IconName::X).size(px(16.)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                                this.space_browse = None;
                                                this.space_rooms = None;
                                                cx.notify();
                                            }),
                                        ),
                                ),
                        )
                        .child(div().flex_1().min_h_0().child(corps)),
                ),
            ));
        }
        // "Manage the space" window: six tabs, at the root level.
        if self.space_dialog.is_some() {
            root = root.child(gpui::deferred(self.render_space_dialog(cx)));
        }
        // Welcome assistant: under "Add a space" and the cropper, which it
        // opens itself (create my space, profile picture).
        if self.onboarding.is_some() {
            root = root.child(gpui::deferred(self.render_onboarding(window, cx)));
        }
        // "Add a space" dialog: above the rail, under the cropper.
        if self.add_space.is_some() {
            root = root.child(gpui::deferred(self.render_add_space(window, cx)));
        }
        // "Room settings" window: same anatomy as that of the spaces.
        if self.room_dialog.is_some() {
            root = root.child(gpui::deferred(self.render_room_dialog(cx)));
        }
        // Cleaning of the empty direct messages: confirmation above.
        if self.clean_dms.is_some() {
            root = root.child(gpui::deferred(self.render_clean_dms(cx)));
        }
        // Share options window: at the root level, like that of the spaces
        // (scrim, outside click, Escape). No `deferred` here: the drop-down
        // menu of the codec is a popover that already defers its drawing, and a
        // nested `deferred` makes GPUI panic ("cannot call defer_draw during
        // deferred drawing").
        if self.share_options.is_some() {
            root = root.child(self.render_share_options(cx));
        }
        // Cropping editor: at the root level, above the surface that opened it
        // (Account panel, space window, room settings). `deferred` puts it
        // after the space window, itself deferred: without this its scrim stays
        // above and swallows the clicks of the cropper.
        if self.crop.is_some() {
            root = root.child(gpui::deferred(self.render_image_cropper(window, cx)));
        }
        // Private preview dialog: last painted surface, without `deferred`
        // because of the drop-down menu of the cameras (popover already
        // deferred).
        if self.camera_modal.is_some() {
            root = root.child(self.render_camera_preview(window, cx));
        }
        #[cfg(debug_assertions)]
        {
            frame_trace::log("TOTAL", &format!("{}", frame_started.elapsed().as_micros()));
            frame_trace::end_frame();
        }
        root
    }
}

/// Transcription session room: private, without transcription content in the
/// voice room. It must appear in no list of rooms, count no unread message and
/// never notify. Single predicate, reused everywhere (rail, counters,
/// notifications, lists of the settings).
pub(crate) fn salon_masque(salon: &Salon) -> bool {
    salon.is_transcript
}

pub fn initialize(cx: &mut App) {
    cx.on_action(|_: &QuitApplication, cx| {
        cx.spawn(async move |cx| {
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    cx.bind_keys([
        KeyBinding::new("escape", CloseOverlay, Some("Sion")),
        KeyBinding::new("ctrl-q", QuitApplication, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, Some("Sion")),
        KeyBinding::new("ctrl-,", ShowSettings, Some("Sion")),
        KeyBinding::new("ctrl-k", FocusSearch, Some("Sion")),
    ]);
}

impl Drop for SionApp {
    fn drop(&mut self) {
        self.close_admin();
        // Stop the players **before** deleting the imports: on Windows, the
        // native player holds the prepared mp4 and an earlier unlink would
        // fail. `Player::stop` does not block the interface; the deletions that
        // follow retry the transient locks.
        if let Some(p) = &self.inline {
            if let Some(request) = p.request {
                self.backend.dispatch(Action::CancelMedia(request));
            }
            if let Some(cancel) = &p.preview_cancel {
                cancel.store(true, std::sync::atomic::Ordering::Release);
            }
            if let Some(player) = &p.player {
                player.stop();
            }
        }
        for player in self.background_players.values() {
            player.stop();
        }
        for overlay in self.overlay.iter().chain(self.previous_overlay.iter()) {
            if let OverlayKind::Player(player) = &overlay.kind {
                player.stop();
            }
        }
        // Normal closing (Ctrl+Q or window manager): the backend has already
        // closed its events, so `Action::DiscardImport` would never run. The
        // exact paths of the draft are deleted here, synchronously, and nothing
        // else: neither the whole `cache/imports`, nor an original, nor the
        // file of another instance.
        let imports = self.backend.directory.join("cache/imports");
        for path in self.import_temp_paths() {
            crate::imports::discard_import_file_sync(&imports, &path);
        }
    }
}

#[cfg(test)]
mod history_fill_tests {
    use super::{
        history_fill_progressed, oldest_message, wants_history, FilSalon, HISTORY_FILL,
    };

    fn fil(messages: usize, a_plus: bool) -> FilSalon {
        let modele = sion_matrix::Message {
            id: String::new(),
            event_id: String::new(),
            transaction_id: None,
            sender_id: "@narkow:sion.test".into(),
            user: "narkow".into(),
            role: "user",
            avatar_url: None,
            ts: 0,
            text: "👉 Poke!".into(),
            formatted_body: None,
            msgtype: Some("m.poke".into()),
            attachments: None,
            edited: None,
            reply_to: None,
            reactions: None,
            poll: None,
            thread: None,
            thread_summary: None,
        };
        FilSalon {
            salon: "!mp:sion.test".into(),
            messages: vec![modele; messages],
            a_plus,
            epingles: vec![],
        }
    }

    #[test]
    fn un_salon_sans_fil_charge_son_historique() {
        assert!(wants_history(None));
        assert!(wants_history(Some(&fil(0, true))));
    }

    #[test]
    fn un_seul_poke_connu_ne_bloque_pas_les_precedents() {
        assert!(wants_history(Some(&fil(1, true))));
        assert!(wants_history(Some(&fil(HISTORY_FILL - 1, true))));
    }

    #[test]
    fn un_fil_complet_ou_sans_suite_attend_le_defilement() {
        assert!(!wants_history(Some(&fil(HISTORY_FILL, true))));
        assert!(!wants_history(Some(&fil(1, false))));
        assert!(!wants_history(Some(&fil(0, false))));
    }

    #[test]
    fn une_remontee_sans_message_plus_ancien_arrete_le_remplissage() {
        let mut timeline = fil(3, true);
        timeline.messages[0].event_id = "$ancien".into();
        timeline.messages[2].event_id = "$recent".into();
        let oldest = oldest_message(Some(&timeline));
        assert_eq!(oldest.as_deref(), Some("$ancien"));
        // First visit to this room: load.
        assert!(history_fill_progressed(None, "!mp:sion.test", &oldest));
        let last = ("!mp:sion.test".to_owned(), oldest.clone());
        // The page brought nothing older (or its timeline has not arrived yet):
        // stop, even when a message arrives live.
        timeline.messages.push(timeline.messages[2].clone());
        assert!(!history_fill_progressed(Some(&last), "!mp:sion.test", &oldest_message(Some(&timeline))));
        // An older message arrived: go on.
        timeline.messages.insert(0, timeline.messages[1].clone());
        timeline.messages[0].event_id = "$plus-ancien".into();
        assert!(history_fill_progressed(Some(&last), "!mp:sion.test", &oldest_message(Some(&timeline))));
        // Another room does not inherit the stop.
        assert!(history_fill_progressed(Some(&last), "!autre:sion.test", &oldest));
    }
}

#[cfg(test)]
mod pending_retry_tests {
    use super::{note_send_failed, retry_action, retry_fields, PendingMessage};

    fn pending(error: Option<&str>) -> PendingMessage {
        PendingMessage {
            room: "!salon:sion.test".into(),
            transaction: "tx-1".into(),
            text: "bonjour".into(),
            reply: Some("$parent".into()),
            edit: Some("$edite".into()),
            thread: None,
            error: error.map(str::to_owned),
            server_event: None,
            created: 0,
        }
    }

    #[test]
    fn un_envoi_sans_erreur_na_rien_a_renvoyer() {
        assert!(retry_action(&pending(None)).is_none());
        assert!(retry_fields(&pending(None)).is_none());
    }

    #[test]
    fn un_renvoi_garde_salon_texte_reponse_edition_et_transaction() {
        let message = pending(Some("réseau indisponible"));
        assert_eq!(
            retry_fields(&message),
            Some((
                "!salon:sion.test",
                "bonjour",
                Some("$parent"),
                Some("$edite"),
                "tx-1"
            ))
        );
        assert!(retry_action(&message).is_some());
    }

    #[test]
    fn deux_echecs_successifs_ne_dupliquent_pas_la_ligne() {
        let mut pending = vec![pending(None)];
        assert!(note_send_failed(&mut pending, "!salon:sion.test", "tx-1", "premier"));
        assert!(note_send_failed(&mut pending, "!salon:sion.test", "tx-1", "second"));
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].error.as_deref(), Some("second"));
        assert!(!note_send_failed(&mut pending, "!salon:sion.test", "tx-2", "orphelin"));
        assert_eq!(pending.len(), 1);
    }
}

#[cfg(test)]
mod overlay_blocking_tests {
    use super::{FormKind, OverlayKind, Page};
    use gpui::RenderImage;
    use std::sync::Arc;

    /// Each page of the product with its expected side: `true` = non-modal side
    /// panel (the chat stays usable), `false` = modal page. The list is written
    /// by hand, not deduced from `settings_panel()`: the test must fail when a
    /// page changes its side by accident.
    fn pages() -> Vec<(Page, bool)> {
        // Notifications (preview) is only added in debug.
        #[cfg_attr(not(debug_assertions), allow(unused_mut))]
        let mut pages = vec![
            (Page::Profile, true),
            (Page::Appearance, false),
            (Page::ChatSettings, false),
            (Page::Audio, false),
            (Page::Camera, false),
            (Page::Models, false),
            (Page::Security, true),
            (Page::Devices, true),
            (Page::Ignored, true),
            (Page::Shortcuts, false),
            (Page::About, false),
            (Page::Discover, false),
            (Page::People, false),
            (Page::Space, false),
            (Page::Admin, false),
        ];
        #[cfg(debug_assertions)]
        pages.push((Page::Notifications, false));
        pages
    }

    /// Each `OverlayKind` that can be built without a decoder: Settings and
    /// Account leave the chat usable, any dialog cuts it. `Player` requires a
    /// real file and decoder; it shares the modal arm of the exhaustive match
    /// of `blocks_chat`.
    #[test]
    fn side_panels_leave_the_chat_usable_and_modals_block_it() {
        for (page, side_panel) in pages() {
            assert_eq!(
                OverlayKind::Page(page.clone()).blocks_chat(),
                !side_panel,
                "{page:?}"
            );
        }
        for kind in [
            OverlayKind::ChatVideo,
            OverlayKind::MessagePreview(None),
            OverlayKind::Form(FormKind::Poll),
            OverlayKind::Form(FormKind::LoginQr),
        ] {
            assert!(kind.blocks_chat());
        }
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 255])),
        )]));
        assert!(
            OverlayKind::Image {
                image,
                name: "apercu.png".into()
            }
            .blocks_chat()
        );
    }
}

/// Resumed session: the button of the form (`render_login`: `login_busy ||
/// restoring`) must never stay stuck on "Signing in…".
#[cfg(test)]
mod restore_finished_tests {
    use super::{reprise_terminee, restoring_connexion};
    use sion_matrix::EtatConnexion;

    /// The fields of `SionApp` that decide the button, plus `connection`, which
    /// tells the first `Deconnecte` of the watch from the next ones.
    struct Formulaire {
        connection: EtatConnexion,
        restoring: bool,
        login_busy: bool,
        session_ouverte: bool,
        /// `session_connue` at the last change of state.
        connue: bool,
    }

    impl Formulaire {
        /// State of the constructor: `restoring: true` until the answer of
        /// `Action::Restore`.
        fn vierge() -> Self {
            Self {
                connection: EtatConnexion::Deconnecte,
                restoring: true,
                login_busy: false,
                session_ouverte: false,
                connue: false,
            }
        }

        /// `Event::Connection` branch of `SionApp::receive`.
        fn connexion(&mut self, state: EtatConnexion) {
            let deconnecte_avant = matches!(self.connection, EtatConnexion::Deconnecte);
            self.connue = super::session_connue(self.restoring, self.session_ouverte);
            let (restoring, _) = restoring_connexion(
                self.restoring,
                self.login_busy,
                deconnecte_avant,
                &state,
            );
            self.restoring = restoring;
            self.login_busy = matches!(state, EtatConnexion::Connexion);
            if matches!(state, EtatConnexion::Connecte { .. }) {
                self.session_ouverte = true;
            }
            if matches!(state, EtatConnexion::Deconnecte) && !deconnecte_avant {
                self.session_ouverte = false;
            }
            self.connection = state;
        }

        fn reprise_terminee(&mut self, resumed: bool) {
            self.restoring = reprise_terminee(self.restoring, resumed);
        }

        /// Exact rule of the main button of `render_login`.
        fn occupe(&self) -> bool {
            self.login_busy || self.restoring
        }
    }

    #[test]
    fn un_profil_vierge_rend_le_formulaire_apres_une_reprise_sans_session() {
        let mut app = Formulaire::vierge();
        // First event of the watch, before the answer of Restore.
        app.connexion(EtatConnexion::Deconnecte);
        assert!(app.occupe(), "la reprise en cours garde le bouton désactivé");
        // `reprendre()` did `send_replace(Deconnecte)`, then answered
        // `Ok(false)`: no session to resume.
        app.connexion(EtatConnexion::Deconnecte);
        app.reprise_terminee(false);
        assert!(!app.restoring);
        assert!(
            !app.occupe(),
            "profil vierge : le bouton doit redevenir actif (« Se connecter »)"
        );
    }

    #[test]
    fn une_reprise_reelle_garde_le_bandeau_puis_rend_le_formulaire() {
        let mut app = Formulaire::vierge();
        app.connexion(EtatConnexion::Deconnecte);
        app.connexion(EtatConnexion::Connexion);
        assert!(
            app.restoring && app.occupe(),
            "une session en cours de reprise reste occupée (bandeau)"
        );
        // `RestoreFinished(resumed = true)` arrives before or after `Connecte`:
        // it must never cut the resumption in progress.
        app.reprise_terminee(true);
        assert!(app.restoring);
        app.connexion(EtatConnexion::Connecte {
            utilisateur: "@alice:sion.test".into(),
            appareil: "GPUI".into(),
            navigateur: false,
        });
        assert!(!app.restoring);
        assert!(app.session_ouverte);
        assert!(app.connue, "session reprise : le salon du démarrage s'applique");
        assert!(!app.occupe());
        // Late arrival: never turns the button on again.
        app.reprise_terminee(true);
        assert!(!app.occupe());
    }

    #[test]
    fn une_nouvelle_connexion_ne_rejoint_pas_le_vocal_du_demarrage() {
        let moi = || EtatConnexion::Connecte {
            utilisateur: "@alice:sion.test".into(),
            appareil: "GPUI".into(),
            navigateur: false,
        };
        let mut app = Formulaire::vierge();
        app.connexion(EtatConnexion::Deconnecte);
        app.connexion(EtatConnexion::Connexion);
        app.connexion(moi());
        // Network cut and return: still the same session.
        app.connexion(EtatConnexion::Erreur { message: "réseau".into() });
        app.connexion(moi());
        assert!(app.connue);
        // Sign-out, then entry through the QR code, a page or a password.
        app.connexion(EtatConnexion::Deconnecte);
        app.connexion(EtatConnexion::Connexion);
        app.connexion(moi());
        assert!(!app.connue);
    }
}
