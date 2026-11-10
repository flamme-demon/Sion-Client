mod account;
mod admin_menu;
mod advanced_settings;
mod albums;
mod appearance;
mod backgrounds;
mod board_editor;
mod board_import;
mod boards;
mod chat;
mod chat_albums;
mod components;
mod composer_files;
mod chat_video;
mod desktop;
mod dialogs;
mod emoji;
mod hover;
mod icons;
mod image_viewer;
mod inline_player;
mod language;
mod layout_settings;
mod link_preview;
mod member_menu;
mod models;
mod navigation;
mod panels;
mod pins;
mod popout;
#[cfg(debug_assertions)]
mod preview;
mod rich_text;
mod settings;
mod settings_parity;
mod shares;
mod transcripts;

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
    input::{Input, InputEvent, InputState},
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
    Layout,
    ChatSettings,
    Audio,
    Camera,
    Models,
    Security,
    Devices,
    Ignored,
    Shortcuts,
    Notifications,
    About,
    Discover,
    People,
    Room,
    Space,
    Admin,
    Summary,
}
impl Page {
    fn account_panel(&self) -> bool {
        matches!(
            self,
            Self::Profile | Self::Security | Self::Devices | Self::Ignored
        )
    }
    fn settings_panel(&self) -> bool {
        matches!(
            self,
            Self::Appearance
                | Self::ChatSettings
                | Self::Audio
                | Self::Shortcuts
                | Self::About
                | Self::Camera
                | Self::Models
                | Self::Notifications
        )
    }
}

#[derive(Clone, Debug)]
enum FormKind {
    DeleteAccount,
    CueUrl,
    CreateRoom,
    CreateSpace,
    JoinRoom,
    DirectMessage,
    Invite,
    Rename,
    Topic,
    ProfileName,
    Password,
    Recover,
    InitializeEncryption,
    RemoveDevice,
    Poll,
    AdminCommand,
    AdminAccount(&'static str),
    EditSound,
    EditMeme,
    DeleteMessage,
    LeaveRoom,
    DeleteBoardEntry,
    Kick,
    VoiceKick,
    Ban,
    Power,
    GenerateVoice,
    Unban,
    RecoveryKey,
    SpaceRename,
    SpaceTopic,
    SpaceInvite,
    SpaceLeave,
    SpaceAttach,
    SpaceDetach,
    Conservation,
    LoginQr,
    ImportSound,
    ImportMeme,
}

struct Field {
    key: &'static str,
    label: &'static str,
    input: Entity<InputState>,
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
        name: String,
    },
    Player(Arc<crate::media::Player>),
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

#[derive(Clone)]
enum UiAction {
    ChatVideo,
    VideoAnalyze,
    VideoInstall,
    VideoDownload,
    VideoQuality(u32),
    AdminDialog(admin_menu::AdminDialog),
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
    SidebarFull,
    LayoutOption(&'static str, String),
    ThemeFile(bool),
    BackgroundPick(String),
    BackgroundOption(String, &'static str, String),
    Panel(&'static str),
    Page(Page),
    Form(FormKind, String),
    Close,
    Submit,
    Login,
    Register,
    Send,
    Reply(String),
    Edit(String),
    CancelReply,
    More,
    Jump(String),
    PreviewMessageClose,
    RefreshPins,
    React(String, String),
    Pin(String),
    Delete(String),
    Copy(String),
    Upload,
    RemoveAttachment(String),
    RetryAttachment(String),
    Emoji(String),
    Query(Query, String),
    Mutate(Mutation, String, Value),
    Check(&'static str),
    ToggleSetting(&'static str),
    Accent(u32),
    Font(f32),
    Volume(f32),
    Logout,
    Avatar,
    Mute,
    Deafen,
    LeaveVoice,
    JoinVoice(String),
    Share,
    Camera,
    Sound(String),
    Meme(String),
    BoardCategory(bool, String),
    BoardTop(bool),
    BoardFavorites(bool),
    BoardFavorite(bool, String),
    BoardVolume(bool, f32),
    BoardEnabled(bool),
    RecordShortcut(&'static str),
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
    Preview(String, String),
    Save(String, String),
    OpenImage(String, String),
    OpenChatImage(String, String),
    ImageNavigate(i32),
    ImageZoom,
    Device(String, String),
    RefreshBoards,
    ExportPreferences,
    ImportPreferences,
    PlayerPause,
    PlayerSeek(i64),
    PlayerVolume(f32),
    PickTranscriptionModel,
    Transcribe,
    MovePanel(String, String),
    Native(&'static str, Value),
    LocalPreview(PathBuf),
    Summarize,
    TranscriptSession(String),
    CameraOption(&'static str, Value),
    PickCameraBackground,
    Push(bool),
    EmojiPicker(String),
    PickEmoji(String),
    EmojiGroup(i64),
    BoardEmoji,
    BoardCategoryValue(String),
    BoardTest,
    ClearBoardEmoji,
    EmojiTab(bool),
    EnableGifs,
    RetryGifs,
    PickGif(String),
    NotificationMode(String),
    ImportStage(&'static str),
    ImportReset,
    ImportListen,
    ImportPublish,
    #[cfg(feature = "native-voice")]
    Popout(String),
}

struct PendingMessage {
    room: String,
    transaction: String,
    text: String,
    edit: Option<String>,
    error: Option<String>,
    server_event: Option<String>,
}

pub struct SionApp {
    admin: admin_menu::AdminState,
    #[cfg(debug_assertions)]
    preview_render_count: u64,
    #[cfg(debug_assertions)]
    preview_background_ticks: u64,
    #[cfg(debug_assertions)]
    preview_texture_reuses: u64,
    accent_picker: Entity<gpui_component::color_picker::ColorPickerState>,
    background_players: HashMap<String, Arc<crate::media::Player>>,
    background_frames: HashMap<String, Arc<RenderImage>>,
    background_requests: HashSet<String>,
    background_seen: HashSet<String>,
    resizing: Option<desktop::ResizeSession>,
    share_gesture: Option<shares::ShareGesture>,
    hovered_voice: Option<(String, Bounds<Pixels>)>,
    member_menu: Option<member_menu::MemberMenu>,
    member_volume: Entity<SliderState>,
    audio_sliders: [Entity<SliderState>; 2],
    background_sliders: [Entity<SliderState>; 7],
    startup_room_applied: bool,
    hover_epoch: u64,
    hover_closing: bool,
    hover_pointer: Point<Pixels>,
    recording_shortcut: Option<&'static str>,
    account_subscription: Option<Subscription>,
    module_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    drop_target: Option<desktop::DropTarget>,
    backend: Arc<Backend>,
    preferences: Preferences,
    palette: Palette,
    connection: EtatConnexion,
    rooms: Vec<Salon>,
    server_navigation: Option<sion_matrix::NavigationAdministration>,
    timelines: HashMap<String, FilSalon>,
    details: HashMap<String, Arc<DetailsSalon>>,
    selecting_rooms: HashSet<String>,
    receipts: HashMap<String, LecturesSalon>,
    pins: HashMap<String, Arc<Vec<pins::PinRow>>>,
    pin_ui: pins::PinUi,
    transcripts: HashMap<String, Vec<sion_matrix::EvenementSion>>,
    transcript_sessions: HashMap<String, String>,
    typing: HashMap<String, Vec<String>>,
    message_documents: HashMap<String, (String, Arc<markdown::mdast::Node>)>,
    trust: Option<EtatVerification>,
    composer: Entity<InputState>,
    files: composer_files::ComposerFiles,
    search: Entity<InputState>,
    member_search: Entity<InputState>,
    member_request: Option<String>,
    members_fingerprint: u64,
    members_rows: Vec<panels::MemberRow>,
    members_list: ListState,
    board_search: [Entity<InputState>; 2],
    board_lists: [ListState; 2],
    board_layout_keys: [u64; 2],
    emoji_search: Entity<InputState>,
    gif_search: Entity<InputState>,
    emoji_picker: Option<emoji::EmojiPicker>,
    link_previews: HashMap<String, Option<crate::links::Preview>>,
    server: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    registration_token: Entity<InputState>,
    register: bool,
    restoring: bool,
    login_busy: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    form_subscriptions: Vec<Subscription>,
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
    board_scope: Option<Option<String>>,
    emoji_images: HashMap<String, Option<Arc<RenderImage>>>,
    emoji_decode_count: u64,
    emoji_budget: crate::image_cache::ImageBudget,
    board_category: [String; 2],
    board_top: [bool; 2],
    board_favorites: [bool; 2],
    images: HashMap<String, Arc<RenderImage>>,
    image_owner: WeakEntity<Self>,
    image_budget: crate::image_cache::ImageBudget,
    image_load_count: u64,
    image_requests: HashSet<String>,
    notice: Option<(String, Instant)>,
    error: Option<String>,
    last_typing: Instant,
    opening_media: Option<u64>,
    player_gain: f32,
    player_image: Option<Arc<RenderImage>>,
    inline: Option<inline_player::InlinePlayer>,
    inline_drag: Option<inline_player::SeekDrag>,
    chat_width: f32,
    previous_overlay: Option<Overlay>,
    image_viewer_scroll: ScrollHandle,
    image_gallery: Option<image_viewer::Gallery>,
    preview_mode: bool,
    preview_label: bool,
    board_sliders: [Entity<SliderState>; 2],
    edit_gain: Entity<SliderState>,
    board_voice_tab: bool,
    board_can_upload: bool,
    shortcuts_active: bool,
    push_shortcut_held: bool,
    connected_at: i64,
    profile_name: Option<String>,
    profile_avatar: Option<String>,
    last_space: Option<String>,
    expanded_voice_rooms: HashSet<String>,
    history_loading: Option<String>,
    qr_request: Option<u64>,
    verification_qr: Option<Arc<RenderImage>>,
    login_qr: Option<Arc<RenderImage>>,
    #[cfg(feature = "native-voice")]
    voice: crate::voice::VoiceSnapshot,
    #[cfg(feature = "native-voice")]
    videos: HashMap<String, Arc<RenderImage>>,
    #[cfg(feature = "native-voice")]
    popouts: HashMap<String, WindowHandle<popout::VideoPopout>>,
    #[cfg(feature = "native-voice")]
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
                .placeholder("https://sionchat.fr")
                .default_value(preferences.server.clone())
        });
        let username = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("gpui.ui.username_or_you_server")));
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("account.deletePassword"))
                .masked(true)
        });
        let registration_token =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.ui.registration_token")));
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
        let accent_picker = cx.new(|cx| {
            gpui_component::color_picker::ColorPickerState::new(window, cx)
                .default_value(rgb(preferences.accent_custom.unwrap_or(preferences.accent)))
        });
        let composer = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("gpui.ui.write_a_message"))
                .default_value(
                    preferences
                        .active_room
                        .as_ref()
                        .and_then(|room| preferences.drafts.get(room))
                        .cloned()
                        .unwrap_or_default(),
                )
                .multi_line(true)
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
        let mut subscriptions = vec![
            cx.subscribe(&member_volume, |this, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(value) = event;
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
            cx.subscribe_in(&audio_sliders[0], window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event;
                this.act(
                    UiAction::SettingNumber("mic-threshold", value.end()),
                    window,
                    cx,
                );
            }),
            cx.subscribe_in(&audio_sliders[1], window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event;
                this.act(
                    UiAction::SettingNumber("noise-mix", value.end()),
                    window,
                    cx,
                );
            }),
            cx.subscribe_in(&edit_gain, window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event;
                if let Some(field) = this
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == "gain"))
                {
                    field.input.update(cx, |input, cx| {
                        input.set_value(value.end().to_string(), window, cx)
                    });
                }
                cx.notify();
            }),
            cx.subscribe_in(&board_sliders[0], window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event;
                this.act(UiAction::BoardVolume(false, value.end()), window, cx);
            }),
            cx.subscribe_in(&board_sliders[1], window, |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event;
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
                    InputEvent::PressEnter { secondary: false } => {
                        this.act(UiAction::Send, window, cx)
                    }
                    InputEvent::Change => {
                        if let Some(room) = this.preferences.active_room.clone() {
                            let value = this.composer.read(cx).value().to_string();
                            this.preferences.drafts.insert(room.clone(), value.clone());
                            this.persist();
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
            cx.subscribe(&gif_search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.request_gifs(cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&password, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false }) {
                    this.act(UiAction::Login, window, cx);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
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
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = receiver.recv().await {
                if view
                    .update_in(cx, |this, window, cx| this.receive(event, window, cx))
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
                    let SliderEvent::Change(value) = event;
                    this.act(
                        UiAction::BackgroundOption(key.into(), "opacity", value.end().to_string()),
                        window,
                        cx,
                    );
                },
            ));
        }
        let mut app = Self {
            chat_video: None,
            admin: admin_menu::AdminState::default(),
            #[cfg(debug_assertions)]
            preview_render_count: 0,
            #[cfg(debug_assertions)]
            preview_background_ticks: 0,
            #[cfg(debug_assertions)]
            preview_texture_reuses: 0,
            accent_picker,
            background_players: HashMap::new(),
            background_frames: HashMap::new(),
            background_requests: HashSet::new(),
            background_seen: HashSet::new(),
            resizing: None,
            share_gesture: None,
            hovered_voice: None,
            member_menu: None,
            member_volume,
            audio_sliders,
            background_sliders,
            startup_room_applied: false,
            audio_settings_active: false,
            audio_level: 0.,
            hover_epoch: 0,
            hover_closing: false,
            hover_pointer: point(px(0.), px(0.)),
            recording_shortcut: None,
            account_subscription: None,
            module_bounds: Rc::default(),
            drop_target: None,
            backend: backend.clone(),
            preferences,
            palette,
            connection: EtatConnexion::Deconnecte,
            rooms: vec![],
            server_navigation: None,
            timelines: HashMap::new(),
            details: HashMap::new(),
            selecting_rooms: HashSet::new(),
            receipts: HashMap::new(),
            pins: HashMap::new(),
            pin_ui: Default::default(),
            transcripts: HashMap::new(),
            transcript_sessions: HashMap::new(),
            typing: HashMap::new(),
            message_documents: HashMap::new(),
            trust: None,
            composer,
            files: Default::default(),
            search,
            member_search,
            member_request: None,
            members_fingerprint: 0,
            members_rows: Vec::new(),
            members_list: ListState::new(0, ListAlignment::Top, px(400.)),
            board_search,
            board_lists: std::array::from_fn(|_| ListState::new(0, ListAlignment::Top, px(100.))),
            board_layout_keys: [0; 2],
            emoji_search,
            gif_search,
            emoji_picker: None,
            link_previews: HashMap::new(),
            server,
            username,
            password,
            registration_token,
            register: false,
            restoring: true,
            login_busy: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
            form_subscriptions: Vec::new(),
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
            board_scope: None,
            emoji_images: HashMap::new(),
            emoji_decode_count: 0,
            emoji_budget: crate::image_cache::ImageBudget::new(8 * 1024 * 1024),
            board_category,
            board_top,
            board_favorites: [false; 2],
            images: HashMap::new(),
            image_owner: cx.entity().downgrade(),
            image_budget: Default::default(),
            image_load_count: 0,
            image_requests: HashSet::new(),
            notice: None,
            error: None,
            last_typing: Instant::now() - Duration::from_secs(10),
            opening_media: None,
            player_gain: 0.7,
            player_image: None,
            inline: None,
            inline_drag: None,
            chat_width: 0.,
            previous_overlay: None,
            image_viewer_scroll: ScrollHandle::new(),
            image_gallery: None,
            preview_mode: false,
            preview_label: true,
            board_sliders,
            edit_gain,
            board_voice_tab: false,
            board_can_upload: false,
            shortcuts_active: false,
            push_shortcut_held: false,
            connected_at: chrono::Utc::now().timestamp_millis(),
            profile_name: None,
            profile_avatar: None,
            last_space: None,
            expanded_voice_rooms: HashSet::new(),
            history_loading: None,
            qr_request: None,
            verification_qr: None,
            login_qr: None,
            #[cfg(feature = "native-voice")]
            voice: Default::default(),
            #[cfg(feature = "native-voice")]
            videos: HashMap::new(),
            #[cfg(feature = "native-voice")]
            popouts: HashMap::new(),
            #[cfg(feature = "native-voice")]
            audio_devices: Value::Null,
        };
        app.focus.focus(window);
        backend.dispatch(Action::Restore);
        app.refresh_language(window, cx);
        app
    }

    fn receive(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if self.admin_event(&event) {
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
                    || data.get("import_cancelled").is_some() =>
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
        let local_player_response = match &event {
            Event::OpenFile { request, .. }
            | Event::PlayerOpened { request, .. }
            | Event::MediaFailed { request, .. } => {
                self.inline
                    .as_ref()
                    .is_some_and(|p| p.request == Some(*request))
                    || (self.image_gallery.is_some() && self.opening_media == Some(*request))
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
        if self.preview_mode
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
                    | Event::PanelBackgroundPicked { .. }
                    | Event::ThemeImported(_)
                    | Event::PlayerTick(_)
                    | Event::MessageRead { .. }
                    | Event::Pins { .. }
                    | Event::PinsFailed { .. }
                    | Event::AttachmentsSelected { .. }
                    | Event::ChatVideo { .. }
                    | Event::ChatVideoProgress { .. }
                    | Event::AttachmentPrepared { .. }
                    | Event::AttachmentSent { .. }
                    | Event::DraftFinished { .. }
            )
        {
            if let Event::PlayerOpened { player, .. } = &event {
                player.stop();
            }
            return;
        }
        match event {
            Event::ChatVideo { id, result } => self.chat_video_result(id, result, window, cx),
            Event::ChatVideoProgress { id, phase, percent } => self.chat_video_progress(id, phase, percent),
            Event::AttachmentsSelected {request,room,paths} => self.attachment_selection(request,room,paths),
            Event::AttachmentPrepared {room,id,result} => self.attachment_prepared(room,id,result,window),
            Event::AttachmentSent {request,room,id,caption} => self.attachment_sent(request,room,id,caption,window,cx),
            Event::DraftFinished {request,room,result} => self.draft_finished(request,room,result,window,cx),
            Event::PlayerFailed {id,message} => {
                if let Some(p) = self.inline.as_mut().filter(|p|p.player.as_ref().is_some_and(|p|p.id==id)) {
                    if let Some(player) = p.player.take() {player.stop();}
                    p.error = Some(message);
                } else if self.overlay.as_ref().is_some_and(|o|matches!(&o.kind,OverlayKind::Player(p) if p.id==id)) {
                    self.stop_player(window);
                    self.overlay = self.previous_overlay.take();
                    self.error = Some(message);
                } else if let Some(player) = self.background_players.values().find(|p|p.id==id) {
                    player.stop();
                    self.error = Some(message);
                }
            },
            Event::InlinePreview {session,request,position,image} => self.inline_preview(session,request,position,image,window),
            Event::ServerNavigation(navigation) => {
                if navigation.as_ref().is_none_or(|n|matches!(&self.connection, EtatConnexion::Connecte {utilisateur,appareil} if utilisateur == &n.utilisateur && appareil == &n.appareil)) {
                    self.server_navigation = navigation;
                    if !self.server_admin() { self.reset_admin(); }
                    if !self.server_admin() && self.overlay.as_ref().is_some_and(|o|matches!(o.kind,OverlayKind::Page(Page::Admin)|OverlayKind::Form(FormKind::AdminAccount(_)|FormKind::AdminCommand))) {
                        self.overlay = None;
                        self.previous_overlay = None;
                    }
                }
            }
            Event::AccountBanner(banner) => {
                if let Some(overlay) = &mut self.overlay {
                    if matches!(overlay.kind, OverlayKind::Page(Page::Profile)) {
                        overlay.data["banner"] = json!(banner);
                    }
                }
            }
            Event::HistoryLoaded { room, error } => {
                if self.history_loading.as_ref() == Some(&room) {
                    self.history_loading = None;
                    if let Some(error) = error {
                        self.error = Some(error);
                    }
                }
            }
            Event::Profile { user, name, avatar } => {
                if user == self.user_id() {
                    self.profile_name = Some(name);
                    self.profile_avatar = avatar;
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
            Event::BackgroundLoaded { key, image, player } => {
                let current = self.preferences.layout.backgrounds.values().any(|config| {
                    crate::backgrounds::key(&config.path, config.mode == "blur") == key
                });
                if current {
                    if let Some(image) = image {
                        if let Some(old) = self.background_frames.insert(key.clone(), image) {
                            let _ = window.drop_image(old);
                        }
                    }
                    if let Some(player) = player {
                        // A visible window keeps animating even when another app
                        // has keyboard focus. Visibility is independent of focus.
                        player.set_paused(false);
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
            } => {
                if user != self.user_id() {
                    return;
                }
                if let Some(expires_at) = expires_at {
                    if let Some(overlay) = &mut self.overlay {
                        if overlay.request == Some(id)
                            && matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr))
                        {
                            overlay.request = None;
                            overlay.fields.clear();
                            overlay.data = json!({ "qr": true, "expires_at": expires_at });
                            self.login_qr = Some(image);
                            cx.spawn(async move |view, cx| {
                                let wait = expires_at
                                    .saturating_sub(chrono::Utc::now().timestamp_millis())
                                    .max(0) as u64;
                                cx.background_executor()
                                    .timer(Duration::from_millis(wait))
                                    .await;
                                let _ = view.update(cx, |_, cx| cx.notify());
                            })
                            .detach();
                        }
                    }
                } else if self.qr_request == Some(id) {
                    self.verification_qr = Some(image);
                }
            }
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
                        transaction: uuid::Uuid::new_v4().to_string(),
                    });
                } else {
                    window.activate_window();
                    self.select_room(target.room, window, cx);
                    self.act(UiAction::Jump(target.event), window, cx);
                }
            }
            Event::Connection(state) => {
                self.restoring = false;
                self.login_busy = matches!(state, EtatConnexion::Connexion);
                if let EtatConnexion::Connecte { .. } = &state {
                    self.connected_at = chrono::Utc::now().timestamp_millis();
                    self.backend.dispatch(Action::LoadProfile);
                    self.password
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    self.error = None;
                }
                if matches!(state, EtatConnexion::Deconnecte) {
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
                    self.rooms.clear();
                    self.server_navigation = None;
                    self.timelines.clear();
                    self.cancel_message_preview();
                    self.pins.clear();
                    self.pin_ui=Default::default();
                    self.chat_rows.clear();
                    self.list.reset(0);
                    self.image_gallery = None;
                    self.message_documents.clear();
                    self.expanded_voice_rooms.clear();
                    self.pending.clear();
                    self.reset_composer_files(window);
                    self.details.clear();
                    self.member_request = None;
                    self.members_fingerprint = 0;
                    self.members_rows.clear();
                    self.members_list.reset(0);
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
                }
                if let EtatConnexion::Erreur { message } = &state {
                    self.error = Some(message.clone());
                }
                self.connection = state;
                self.restore_composer_files();
            }
            Event::Rooms(rooms) => {
                self.rooms = rooms;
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
                    } else {
                        if let Some(room) = self
                            .rooms
                            .iter()
                            .filter(|r| !r.is_space && !r.is_soundboard && r.membership == "join")
                            .max_by_key(|r| r.last_activity)
                            .map(|r| r.id.clone())
                        {
                            self.select_room(room, window, cx);
                        }
                    }
                }
            }
            Event::Timeline(timeline) => {
                if !self.preview_mode && self.preferences.active_room.as_deref()==Some(timeline.salon.as_str())
                    && self.preferences.panels.iter().any(|p|p=="pins")
                    && (self.pins.get(&timeline.salon).is_none() || self.timelines.get(&timeline.salon).is_some_and(|t|t.epingles!=timeline.epingles)) {
                    self.backend.dispatch(Action::Pins(timeline.salon.clone()));
                }
                if self.image_gallery.as_ref().is_some_and(|g|g.room==timeline.salon && !g.current_exists(&timeline.messages)) {
                    self.close_image_gallery(window);
                }
                if self.inline.as_ref().is_some_and(|p|!p.detached && p.room == timeline.salon && !timeline.messages.iter().any(|m|m.event_id == p.event && m.attachments.as_ref().is_some_and(|a|a.iter().any(|a|a.id == p.attachment)))) {
                    self.stop_inline(window);
                }
                self.notify_new_message(&timeline, window);
                #[cfg(feature = "native-voice")]
                if !self.preview_mode
                    && (self.preferences.active_room.as_ref() == Some(&timeline.salon)
                        || self.voice.room.as_ref() == Some(&timeline.salon)
                        || self.rooms.iter().any(|r| r.id == timeline.salon && r.is_dm))
                    && timeline.messages.iter().any(|m| {
                        m.msgtype.as_deref() == Some("m.poke")
                            && m.sender_id != self.user_id()
                            && m.ts >= self.connected_at
                            && !self.timelines.get(&timeline.salon).is_some_and(|old| {
                                old.messages.iter().any(|p| p.event_id == m.event_id)
                            })
                    })
                {
                    self.backend.voice.play_cue(crate::cues::Cue::Poke);
                }
                let active = self.preferences.active_room.as_ref() == Some(&timeline.salon);
                let old = self
                    .timelines
                    .get(&timeline.salon)
                    .map(|t| t.messages.as_slice())
                    .unwrap_or(&[]);
                let new_rows = active.then(|| albums::groups(&timeline.messages));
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
                self.timelines.insert(timeline.salon.clone(), timeline);
                if active {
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
                    if let Some(index) = anchor.and_then(|anchor| {
                        self.active_messages()
                            .iter()
                            .position(|message| message.event_id == anchor)
                    }).and_then(|index| albums::row_for_message(&self.chat_rows, index)) {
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
                    }
                    Err(error) => self.error = Some(error),
                }
            }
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
                #[cfg(feature = "native-voice")]
                if event.type_ == "com.sion.voice_kick"
                    && self.voice.room.as_ref() == Some(&event.salon)
                {
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::ModerationEvent(event.clone()));
                }
                if event.type_ == "com.sion.transcript"
                    || event.type_ == "com.sion.transcript.session"
                {
                    let entries = self.transcripts.entry(event.salon.clone()).or_default();
                    if !entries.iter().any(|entry| entry.event_id == event.event_id) {
                        entries.push(event);
                    }
                    if entries.len() > 2000 {
                        entries.drain(..entries.len() - 2000);
                    }
                } else if event.content.get("com.sion.soundboard").is_some()
                    || event.content.get("com.sion.meme").is_some()
                {
                    if self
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
            }
            Event::TranscriptHistory { room, events } => {
                self.transcripts.insert(room, events);
            }
            Event::Trust(trust) => {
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
                self.trust = Some(trust);
            }
            Event::Boards {
                board,
                sounds,
                memes,
                can_upload,
            } if board == self.board => {
                self.sounds = sounds;
                self.memes = memes;
                self.board_can_upload = can_upload;
            }
            Event::Boards { .. } => {}
            Event::CueImported { key, settings } => {
                self.preferences.voice_sounds.insert(key, settings);
                self.persist();
                self.sync_voice_settings();
            }
            Event::LinkPreview { url, preview } => {
                if let Some(entry) = self.link_previews.get_mut(&url) {
                    *entry = preview;
                }
                if self.preferences.link_previews {
                    for (i, message) in self.active_messages().iter().enumerate() {
                        if crate::links::first_url(&message.text).as_deref() == Some(url.as_str()) {
                            if let Some(row) = albums::row_for_message(&self.chat_rows, i) {
                                self.list.splice(row..row + 1, 1);
                            }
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
                        .input
                        .update(cx, |input, cx| input.set_value(path.clone(), window, cx));
                }
                if tool == "ffmpeg" {
                    self.preferences.ffmpeg_path = path;
                } else if tool == "yt-dlp" {
                    self.preferences.ytdlp_path = path;
                }
                self.persist();
            }
            Event::BoardTested { request, result } => {
                if let Some(overlay) = &mut self.overlay {
                    if overlay.data["test_request"].as_u64() == Some(request) {
                        overlay.data["testing"] = json!(false);
                        overlay.error = result.err();
                    }
                }
            }
            Event::Gifs { request, result } => {
                if let Some(picker) = &mut self.emoji_picker {
                    if picker.request == request && picker.gif {
                        picker.gif_loading = false;
                        picker.task_finished();
                        match result {
                            Ok(gifs) => picker.gifs = gifs,
                            Err(error) => picker.gif_error = Some(error),
                        }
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
                if let Some(file) = data["import_preview"]["file"].as_str() {
                    if self.overlay.as_ref().and_then(|o| o.request) != Some(id) {
                        self.backend.dispatch(Action::DiscardImport(file.into()));
                        return;
                    }
                }
                if let Some(menu) = &mut self.member_menu {
                    if menu.request == id {
                        menu.data = data;
                        cx.notify();
                        return;
                    }
                }
                let created_room = data.get("room").and_then(Value::as_str).map(str::to_owned);
                if let Some(space) = data.get("space").and_then(Value::as_str) {
                    self.preferences.active_space = Some(space.into());
                    self.persist();
                }
                if let Some(overlay) = &mut self.overlay {
                    if overlay.request == Some(id) {
                        overlay.request = None;
                        overlay.error = None;
                        if let Some(metadata) = data.get("import") {
                            for field in &overlay.fields {
                                let value = match field.key {
                                    "source" => Some(
                                        metadata["source"].as_str().unwrap_or_default().to_owned(),
                                    ),
                                    "url" => Some(
                                        metadata["url"].as_str().unwrap_or_default().to_owned(),
                                    ),
                                    "name" => metadata["name"].as_str().map(str::to_owned),
                                    "start" => Some("0".into()),
                                    "end" => metadata["duration"].as_f64().map(|duration| {
                                        duration
                                            .min(
                                                if matches!(
                                                    overlay.kind,
                                                    OverlayKind::Form(FormKind::ImportMeme)
                                                ) {
                                                    10.
                                                } else {
                                                    20.
                                                },
                                            )
                                            .to_string()
                                    }),
                                    _ => None,
                                };
                                if let Some(value) = value {
                                    if field.key == "name"
                                        && !field.input.read(cx).value().trim().is_empty()
                                    {
                                        continue;
                                    }
                                    field
                                        .input
                                        .update(cx, |input, cx| input.set_value(value, window, cx));
                                }
                            }
                        }
                        if matches!(overlay.kind, OverlayKind::Form(_))
                            && data.get("key").is_none()
                            && data.get("reply").is_none()
                            && data.get("local_audio").is_none()
                            && data.get("conservation").is_none()
                            && data.get("conservation_preview").is_none()
                            && data.get("import").is_none()
                            && data.get("import_preview").is_none()
                            && data.get("import_cancelled").is_none()
                        {
                            let room = data.get("room").and_then(Value::as_str).map(str::to_owned);
                            self.overlay = self.previous_overlay.take();
                            self.notice = Some((t("gpui.ui.changes_saved").into(), Instant::now()));
                            if let Some(room) = room {
                                self.select_room(room, window, cx);
                            }
                        } else if data.is_null() {
                            overlay.success = Some(t("gpui.ui.changes_saved").into());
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
                        } else if data.get("import_cancelled").is_none() {
                            overlay.data = data;
                        }
                    }
                }
                if let Some(room) = created_room {
                    self.select_room(room, window, cx);
                }
            }
            Event::Failed { id, message } => {
                if id == Some(0) {
                    self.board_scope = None;
                }
                self.restoring = false;
                self.login_busy = false;
                if let Some(overlay) = &mut self.overlay {
                    if id.is_some() && overlay.request == id {
                        overlay.request = None;
                        overlay.error = Some(message);
                    } else {
                        self.error = Some(message);
                    }
                } else {
                    self.error = Some(message);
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
                if let Some(pending) = self
                    .pending
                    .iter_mut()
                    .find(|p| p.room == room && p.transaction == transaction)
                {
                    pending.error = Some(message);
                } else {
                    self.error = Some(message);
                }
            }
            Event::Notice(message) => {
                self.notice = Some((message, Instant::now()));
            }
            Event::Preferences(preferences) => {
                self.preferences = preferences;
                self.palette = Palette::new(&self.preferences);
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
            Event::TranscriptionModel(path) => {
                if let Some(preset) = Preferences::asr_preset(&path) {
                    self.preferences.transcription_preset = preset.into();
                }
                self.preferences.transcription_model = Some(path);
                self.persist();
            }
            Event::AsrInstalled { preset, path } => {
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
            Event::CameraBackground(path) => {
                self.preferences.camera_settings["backgroundPath"] = json!(path);
                self.preferences.camera_settings["background"] = json!("image");
                self.apply_camera_settings();
            }
            Event::Progress {
                id,
                operation,
                percent,
            } => {
                if let Some(overlay) = &mut self.overlay {
                    if overlay.request == Some(id) {
                        overlay.success =
                            Some(if matches!(overlay.kind, OverlayKind::Page(Page::About)) {
                                format!("{} {percent} %", t("gpui.advanced.installing"))
                            } else {
                                format!("{operation} : {percent} %")
                            });
                    }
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
            Event::MediaFailed { request, message } => {
                if self.inline_failed(request,message.clone()) { cx.notify();return }
                if self.opening_media != Some(request) {
                    return;
                }
                self.opening_media = None;
                self.error = Some(message);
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
                    title: player
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into(),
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
                for (key, player) in &self.background_players {
                    if player.id == id {
                        if let Some(mut image) = player.take_frame() {
                            #[cfg(debug_assertions)]
                            {
                                self.preview_background_ticks += 1;
                            }
                            if let Some(old) = self.background_frames.get(key) {
                                let reused = Arc::get_mut(&mut image)
                                    .is_some_and(|next| window.reuse_image(old, next));
                                #[cfg(debug_assertions)]
                                if reused {
                                    self.preview_texture_reuses += 1;
                                }
                                if !reused {
                                    let _ = window.drop_image(old.clone());
                                }
                            }
                            self.background_frames.insert(key.clone(), image);
                        }
                    }
                }
                if let Some(Overlay {
                    kind: OverlayKind::Player(player),
                    ..
                }) = &self.overlay
                {
                    if player.id == id {
                        if let Some(mut image) = player.take_frame() {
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
                if let Some(image) = image {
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
                }
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-images.json"),
                        json!({"requests":self.image_load_count,"loaded":self.images.len(),"bytes":self.image_budget.bytes()}).to_string(),
                    );
                }
            }
            #[cfg(feature = "native-voice")]
            Event::Voice(crate::voice::VoiceEvent::State(ref state)) if self.voice == *state => {
                return;
            }
            #[cfg(feature = "native-voice")]
            Event::Voice(event) => self.receive_voice(event, window, cx),
        }
        cx.notify();
    }

    fn user_id(&self) -> &str {
        match &self.connection {
            EtatConnexion::Connecte { utilisateur, .. } => utilisateur,
            _ => "",
        }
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
        let reply = message.reply_to.as_ref().is_some_and(|reply| {
            old.is_some_and(|timeline| {
                timeline.messages.iter().any(|previous| {
                    previous.event_id == reply.event_id && previous.sender_id == self.user_id()
                })
            })
        });
        #[cfg(feature = "native-voice")]
        let voice = self.voice.room.as_ref() == Some(&timeline.salon);
        #[cfg(not(feature = "native-voice"))]
        let voice = false;
        if !crate::notifications::should_notify(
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
    fn refresh_list(&mut self) {
        self.chat_rows = albums::groups(self.active_messages());
        #[cfg(debug_assertions)]
        self.trace_chat_rows();
        self.list.reset(
            self.chat_rows.len()
                + self
                    .pending
                    .iter()
                    .filter(|p| self.preferences.active_room.as_ref() == Some(&p.room))
                    .count(),
        );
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
        let needs_history = self
            .timelines
            .get(&room)
            .is_none_or(|timeline| timeline.messages.is_empty() && timeline.a_plus);
        if self.preferences.active_room.as_ref() == Some(&room)
            && (self.details.contains_key(&room) || self.selecting_rooms.contains(&room))
            && (!needs_history || self.history_loading.as_ref() == Some(&room))
        {
            return;
        }
        if let Some(previous) = self.preferences.active_room.clone() {
            self.preferences
                .drafts
                .insert(previous, self.composer.read(cx).value().to_string());
        }
        self.emoji_picker = None;
        self.preferences.active_room = Some(room.clone());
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
        self.chat_rows = albums::groups(self.active_messages());
        self.list = ListState::new(self.chat_rows.len(), ListAlignment::Bottom, px(600.));
        if self.selecting_rooms.insert(room.clone()) {
            self.backend.dispatch(Action::Select(room.clone()));
        }
        if needs_history {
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
            self.sounds.clear();
            self.memes.clear();
            self.board_can_upload = false;
            self.backend.dispatch(Action::Query {
                id: 0,
                kind: Query::Boards,
                room: self.board.clone().unwrap_or_default(),
                term: String::new(),
            });
        }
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

    fn act(&mut self, action: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            UiAction::AdminDialog(d) => self.open_admin_dialog(d, window, cx),
            UiAction::AdminForm(k, target) => self.open_admin_form(k, target, window, cx),
            UiAction::AdminRefresh => self.admin_refresh(),
            UiAction::AdminRoomFilter(k) => self.admin_set_filter(k),
            UiAction::AdminRoomReview(room) => self.admin_review_room(room),
            UiAction::AdminDeleteRoom(room) => self.confirm_admin_room(room),
            UiAction::AdminManageSpace(room) => {
                self.close_admin();
                self.act(UiAction::Space(Some(room)), window, cx);
                self.open_page(Page::Space, window, cx);
            }
            UiAction::AdminChoice(k, v) => {
                if let Some(o) = &mut self.overlay {
                    if o.request.is_none() {
                        o.flags.insert(k, v);
                    }
                }
            }
            UiAction::InlinePlay {
                room,
                event,
                attachment,
                url,
                name,
            } => self.open_inline(room, event, attachment, url, name, window, cx),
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
                let name = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == "name"))
                    .map(|f| f.input.read(cx).value().to_string())
                    .unwrap_or_default();
                if !name.trim().is_empty() && self.profile_name.as_deref() != Some(name.as_str()) {
                    if self.preview_mode {
                        self.profile_name = Some(name);
                        self.preview_settings_action("account-name", "");
                    } else {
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
                if self.preview_mode {
                    self.preview_settings_action(
                        "account-banner",
                        if clear { "remove" } else { "pick" },
                    );
                } else {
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
                self.recording_shortcut = Some(kind);
                self.focus.focus(window);
            }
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
            UiAction::ImportReset => {
                if let Some(overlay) = &mut self.overlay {
                    if let Some(path) = overlay.data["import_preview"]["file"].as_str() {
                        self.backend.dispatch(Action::DiscardImport(path.into()));
                    }
                    let duration = overlay.data["import_fields"]["source_duration"].clone();
                    overlay.data = json!({"import":{"duration":duration}});
                }
            }
            UiAction::ImportListen => self.listen_import(window, cx),
            UiAction::ImportPublish => self.publish_board_import(window, cx),
            UiAction::ImportStage(stage) => {
                let Some(overlay) = &self.overlay else { return };
                if overlay.request.is_some() {
                    return;
                }
                let mut fields = serde_json::Map::new();
                for field in &overlay.fields {
                    fields.insert(
                        field.key.into(),
                        json!(field.input.read(cx).value().to_string()),
                    );
                }
                fields.insert(
                    "meme".into(),
                    json!(matches!(
                        overlay.kind,
                        OverlayKind::Form(FormKind::ImportMeme)
                    )),
                );
                fields.insert(
                    "source_duration".into(),
                    overlay.data["import"]["duration"].clone(),
                );
                let board = (!overlay.room.is_empty()).then(|| overlay.room.clone());
                let id = self.next_request();
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = Some(id);
                    overlay.error = None;
                }
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.preview_import(id, stage, Value::Object(fields), board, window, cx);
                    cx.notify();
                    return;
                }
                self.backend.dispatch(Action::MediaImport {
                    id,
                    stage: stage.into(),
                    fields: Value::Object(fields),
                    board,
                });
            }
            UiAction::NotificationMode(mode) => {
                self.preferences.notification_mode = mode;
                self.persist();
            }
            #[cfg(feature = "native-voice")]
            UiAction::Popout(key) => {
                let frame = self.videos.get(&key).cloned();
                if let Some(handle) = self.popouts.get(&key) {
                    if handle
                        .update(cx, |_, window, _| window.activate_window())
                        .is_ok()
                    {
                        return;
                    }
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
                    |_, cx| cx.new(|_| popout::VideoPopout { frame }),
                ) {
                    Ok(handle) => {
                        self.popouts.insert(key, handle);
                    }
                    Err(error) => self.error = Some(error.to_string()),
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
            UiAction::Space(space) => {
                self.cancel_chat_video();
                if matches!(self.overlay.as_ref().map(|o| &o.kind), Some(OverlayKind::ChatVideo)) { self.overlay = None; }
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
            UiAction::SidebarFull => {
                self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Full;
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
                    }
                    key if key.starts_with("size-") => {
                        if let Ok(value) = value.parse::<f32>() {
                            self.preferences.layout.set_size(&key[5..], value);
                        }
                    }
                    "channel-sort" => self.preferences.channel_sort = value,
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
                } else {
                    self.preferences.panels.push(panel.into());
                }
                if panel == "soundboard" || panel == "memeboard" {
                    self.update_board();
                }
                if let Some(room) = &self.preferences.active_room {
                    if panel == "pins" {
                        if !self.preview_mode {
                            self.backend.dispatch(Action::Pins(room.clone()));
                        }
                    }
                    if panel == "transcription" {
                        self.backend.dispatch(Action::Transcripts(room.clone()));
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
            UiAction::Page(page) => self.open_page(page, window, cx),
            UiAction::Form(kind, target) => self.open_form(kind, target, window, cx),
            UiAction::Close => {
                if self.inline.as_ref().is_some_and(|p| p.fullscreen) {
                    self.fullscreen_inline(window);
                    cx.notify();
                    return;
                }
                if self.admin_close_level() {
                    cx.notify();
                    return;
                }
                if self.emoji_picker.is_some() {
                    self.close_emoji_picker(window, cx);
                    cx.notify();
                    return;
                }
                if self.member_menu.take().is_some() {
                    self.queue_voice_hover(None, cx);
                    cx.notify();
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
                if let Some(path) = self
                    .overlay
                    .as_ref()
                    .and_then(|overlay| overlay.data["import_preview"]["file"].as_str())
                {
                    self.backend.dispatch(Action::DiscardImport(path.into()));
                }
                if let Some(image) = self.login_qr.take() {
                    let _ = window.drop_image(image);
                }
                if let Some(id) = self.overlay.as_ref().and_then(|overlay| overlay.request) {
                    self.backend.dispatch(Action::CancelOperation(id));
                }
                if let Some(request) = self.opening_media.take() {
                    self.backend.dispatch(Action::CancelMedia(request));
                }
                self.stop_player(window);
                self.overlay = self.previous_overlay.take();
                self.image_gallery = None;
                self.error = None;
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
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
                        .map(|f| (f.key.into(), json!(f.input.read(cx).value().to_string())))
                        .collect();
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-submission.json"),
                        json!(fields).to_string(),
                    );
                    return;
                }
                self.submit_form(window, cx);
            }
            UiAction::Register => {
                self.register = !self.register;
                self.error = None;
            }
            UiAction::Login => {
                if self.login_busy {
                    return;
                }
                let server = self.server.read(cx).value().trim().to_owned();
                let username = self.username.read(cx).value().trim().to_owned();
                let password = self.password.read(cx).value().to_string();
                if server.is_empty() || username.is_empty() || password.is_empty() {
                    self.error = Some(t("gpui.ui.enter_your_server_username_and_password").into());
                } else {
                    self.preferences.server = server.clone();
                    self.persist();
                    self.login_busy = true;
                    self.error = None;
                    let token = self.registration_token.read(cx).value().to_string();
                    self.backend.dispatch(Action::Login {
                        server,
                        username,
                        password,
                        token: (!token.is_empty()).then_some(token),
                        register: self.register,
                    });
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
                self.pending.push(PendingMessage {
                    room: room.clone(),
                    transaction: transaction.clone(),
                    text: text.clone(),
                    edit: self.edit.clone(),
                    error: None,
                    server_event: None,
                });
                self.backend.dispatch(Action::Send {
                    room: room.clone(),
                    text,
                    reply: self.reply.take(),
                    edit: self.edit.take(),
                    transaction,
                });
                self.pin_ui.composer_target = None;
                self.composer
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.preferences.drafts.remove(&room);
                self.persist();
                self.refresh_list();
                self.backend.dispatch(Action::Typing {
                    room,
                    active: false,
                });
            }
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
            UiAction::More => {
                if let Some(room) = self
                    .preferences
                    .active_room
                    .clone()
                    .filter(|_| self.history_loading.is_none())
                {
                    self.history_loading = Some(room.clone());
                    self.backend.dispatch(Action::More(room));
                }
            }
            UiAction::Jump(event) => {
                if let Some(index) = self
                    .active_messages()
                    .iter()
                    .position(|m| m.event_id == event)
                {
                    if let Some(row) = albums::row_for_message(&self.chat_rows, index) {
                        self.close_message_preview_if_open(window);
                        self.list.scroll_to_reveal_item(row);
                        self.highlight_message(event, cx);
                    }
                } else {
                    self.open_message_preview(event, window);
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
            UiAction::Delete(event) => self.open_form(FormKind::DeleteMessage, event, window, cx),
            UiAction::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.notice = Some((t("gpui.ui.copied").into(), Instant::now()));
            }
            UiAction::ChatVideo => self.open_chat_video(window, cx),
            UiAction::VideoAnalyze => self.start_chat_video(crate::chat_video::Step::Probe { url: self.video_url(cx) }),
            UiAction::VideoInstall => self.start_chat_video(crate::chat_video::Step::Install),
            UiAction::VideoDownload => self.download_chat_video(cx),
            UiAction::VideoQuality(height) => { if let Some(video) = &mut self.chat_video { if video.request.is_none() { video.height = Some(height); } } },
            UiAction::Upload => self.pick_attachments(),
            UiAction::RemoveAttachment(id) => self.remove_attachment(&id,window),
            UiAction::RetryAttachment(id) => self.retry_attachment(&id),
            UiAction::Emoji(emoji) => {
                self.composer
                    .update(cx, |input, cx| input.insert(emoji, window, cx));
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
                        .input
                        .update(cx, |input, cx| input.set_value(value, window, cx));
                }
            }
            UiAction::BoardTest => self.test_board_sound(cx),
            UiAction::BoardEmoji => self.open_emoji_picker(EmojiTarget::BoardField, window, cx),
            UiAction::ClearBoardEmoji => {
                self.emoji_picker = None;
                if let Some(field) = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == "emoji"))
                {
                    field
                        .input
                        .update(cx, |input, cx| input.set_value("", window, cx));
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
            UiAction::ToggleSetting(key) => self.toggle_setting(key, window, cx),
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
            UiAction::Volume(delta) => {
                self.preferences.sound_volume =
                    (self.preferences.sound_volume + delta).clamp(0., 1.);
                self.persist();
                #[cfg(feature = "native-voice")]
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::Devices(
                        self.preferences.clone(),
                    ));
            }
            UiAction::Logout => {
                self.cancel_chat_video();
                self.reset_admin();
                self.stop_inline(window);
                self.stop_player(window);
                self.backend.dispatch(Action::Logout);
            }
            UiAction::Avatar => {
                if self.preview_mode {
                    self.preview_settings_action("account-avatar", "");
                } else {
                    self.backend.dispatch(Action::ProfileAvatar);
                }
            }
            UiAction::PickTranscriptionModel => {
                self.backend.dispatch(Action::PickTranscriptionModel)
            }
            UiAction::PickCameraBackground => self.backend.dispatch(Action::PickCameraBackground),
            UiAction::CameraOption(key, value) => {
                if key == "device" {
                    self.preferences.camera_device = value.as_str().unwrap_or_default().into();
                } else {
                    self.preferences.camera_settings[key] = value;
                }
                self.apply_camera_settings();
            }
            UiAction::Transcribe => {
                #[cfg(feature = "native-voice")]
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::Transcribe(
                        self.preferences.clone(),
                    ));
            }
            UiAction::BoardCategory(meme, category) => {
                self.board_category[usize::from(meme)] = category;
                self.board_top[usize::from(meme)] = false;
                self.preferences.board_categories = self.board_category.clone();
                self.preferences.board_top = self.board_top;
                self.persist();
            }
            UiAction::BoardTab(voices) => self.board_voice_tab = voices,
            UiAction::BoardTop(meme) => {
                self.board_top[usize::from(meme)] = !self.board_top[usize::from(meme)];
                self.board_category[usize::from(meme)].clear();
                self.preferences.board_categories = self.board_category.clone();
                self.preferences.board_top = self.board_top;
                self.persist();
            }
            UiAction::BoardFavorites(meme) => {
                self.board_favorites[usize::from(meme)] = !self.board_favorites[usize::from(meme)];
            }
            UiAction::BoardVolume(meme, value) => {
                if value.is_finite() {
                    if meme {
                        self.preferences.meme_volume = value.clamp(0., 1.);
                    } else {
                        self.preferences.sound_volume = value.clamp(0., 1.);
                    }
                    self.persist();
                    #[cfg(feature = "native-voice")]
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
                #[cfg(feature = "native-voice")]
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
            UiAction::Save(url, name) => self.backend.dispatch(Action::SaveMedia { url, name }),
            UiAction::OpenImage(url, name) => {
                self.image_gallery = None;
                self.open_image_url(url, name, window);
            }
            UiAction::OpenChatImage(event, image) => self.open_chat_image(&event, &image, window),
            UiAction::ImageNavigate(direction) => self.navigate_image(direction, window),
            UiAction::ImageZoom => {
                self.image_viewer_scroll.set_offset(point(px(0.), px(0.)));
                if let Some(overlay) = &mut self.overlay {
                    let zoomed = overlay.data["zoomed"].as_bool().unwrap_or(false);
                    overlay.data["zoomed"] = json!(!zoomed);
                }
            }
            UiAction::RefreshBoards => {
                self.backend.dispatch(Action::Query {
                    id: 0,
                    kind: Query::Boards,
                    room: self.board.clone().unwrap_or_default(),
                    term: String::new(),
                });
            }
            UiAction::ExportPreferences => self.export_preferences(),
            UiAction::ImportPreferences => self.import_preferences(cx),
            UiAction::Native(command, fields) => {
                if !self.preview_mode && self.overlay.as_ref().is_some_and(|o| o.request.is_some())
                {
                    return;
                }
                if matches!(command, "asr-select" | "asr-model") {
                    if let Some(preset) = fields["model"].as_str() {
                        if self.preferences.transcription_preset != preset {
                            self.preferences.transcription_model = None;
                        }
                        self.preferences.transcription_preset = preset.into();
                        self.persist();
                    }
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
                self.close_image_gallery(window);
                self.previous_overlay = self.overlay.take();
                self.open_file(path, None, window, cx);
            }
            UiAction::Summarize => {
                let transcript = self
                    .selected_transcript()
                    .iter()
                    .map(|event| {
                        format!(
                            "{} : {}",
                            event.sender,
                            event.content["text"].as_str().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.open_page(Page::Summary, window, cx);
                self.act(
                    UiAction::Native("summary-generate", json!({ "transcript": transcript })),
                    window,
                    cx,
                );
            }
            UiAction::TranscriptSession(session) => {
                if let Some(room) = &self.preferences.active_room {
                    self.transcript_sessions.insert(room.clone(), session);
                }
            }
            UiAction::PlayerPause => {
                if let Some(Overlay {
                    kind: OverlayKind::Player(player),
                    ..
                }) = &self.overlay
                {
                    player.toggle_pause();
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
            UiAction::PlayerVolume(delta) => {
                self.player_gain = (self.player_gain + delta).clamp(0., 1.);
                if let Some(Overlay {
                    kind: OverlayKind::Player(player),
                    ..
                }) = &self.overlay
                {
                    let _ = player.audio.set_gain(self.player_gain);
                }
                self.persist();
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
        } else if mime.starts_with("audio/") || mime.starts_with("video/") {
            self.start_player(path, 0);
        } else {
            self.backend.runtime.spawn_blocking(move || {
                if let Err(error) = open::that(path) {
                    log::warn!("Ouverture du fichier : {error}");
                }
            });
        }
    }

    fn start_player(&mut self, path: PathBuf, offset: u64) {
        self.start_player_gain(path, offset, self.preferences.sound_volume);
    }

    fn start_player_gain(&mut self, path: PathBuf, offset: u64, gain: f32) {
        self.player_gain = gain.clamp(0., 3.);
        let request = self.next_request();
        self.opening_media = Some(request);
        self.notice = Some((t("gpui.ui.loading_media").into(), Instant::now()));
        let tx = self.backend.events.clone();
        self.backend.runtime.spawn_blocking(move || {
            let event =
                match crate::media::Player::open_with_state(path, offset, gain, true, tx.clone()) {
                    Ok(player) => Event::PlayerOpened { request, player },
                    Err(error) => Event::MediaFailed {
                        request,
                        message: error.to_string(),
                    },
                };
            let _ = tx.send_blocking(event);
        });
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

    fn voice_action(&mut self, action: UiAction, _window: &mut Window, _cx: &mut Context<Self>) {
        if let UiAction::Push(pressed) = &action {
            self.push_shortcut_held = self.preferences.push_to_talk && *pressed;
        }
        #[cfg(all(debug_assertions, feature = "native-voice"))]
        if self.preview_mode {
            // Layout fixtures exercise the call controls without opening
            // microphones, a Matrix session or a LiveKit connection.
            match action {
                UiAction::JoinVoice(room) => {
                    self.voice.room = Some(room);
                    if self.preferences.join_muted {
                        self.voice.muted = true;
                    }
                }
                UiAction::LeaveVoice => self.voice.room = None,
                UiAction::Mute => self.voice.muted = !self.voice.muted,
                UiAction::Deafen => self.voice.deafened = !self.voice.deafened,
                UiAction::Device(kind, id) => {
                    if kind == "input" {
                        self.preferences.input_device = id;
                    } else {
                        self.preferences.output_device = id;
                    }
                    self.persist();
                }
                UiAction::Push(pressed) if self.preferences.push_to_talk => {
                    self.voice.muted = !pressed
                }
                _ => {}
            }
            return;
        }
        #[cfg(feature = "native-voice")]
        {
            use crate::voice::VoiceCommand;
            let command = match action {
                UiAction::JoinVoice(room) => VoiceCommand::Join(room),
                UiAction::LeaveVoice => VoiceCommand::Leave,
                UiAction::Mute => VoiceCommand::Mute(!self.voice.muted),
                UiAction::Deafen => VoiceCommand::Deafen(!self.voice.deafened),
                UiAction::Share => VoiceCommand::Share,
                UiAction::Camera => VoiceCommand::Camera,
                UiAction::Push(pressed) => VoiceCommand::Push(pressed),
                UiAction::Device(kind, id) => {
                    if kind == "input" {
                        self.preferences.input_device = id.clone();
                    } else {
                        self.preferences.output_device = id.clone();
                    }
                    self.persist();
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
        #[cfg(not(feature = "native-voice"))]
        {
            let _ = action;
            self.error = Some(t("gpui.ui.this_build_does_not_include_the_voice_engine").into());
        }
    }

    #[cfg(feature = "native-voice")]
    fn receive_voice(
        &mut self,
        event: crate::voice::VoiceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::voice::VoiceEvent;
        match event {
            VoiceEvent::State(state) => {
                if state.room.is_none() {
                    for (_, image) in self.videos.drain() {
                        let _ = window.drop_image(image);
                    }
                    for (_, handle) in self.popouts.drain() {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
                self.voice = state;
            }
            VoiceEvent::Frames => {
                for (key, frame) in self.backend.voice.frames.take() {
                    if self.voice.room.is_none() {
                        continue;
                    }
                    if let Some(handle) = self.popouts.get(&key) {
                        let current = frame.clone();
                        if handle
                            .update(cx, |view, _, cx| {
                                view.frame = Some(current);
                                cx.notify();
                            })
                            .is_err()
                        {
                            self.popouts.remove(&key);
                        }
                    }
                    if let Some(old) = self.videos.insert(key, frame) {
                        let _ = window.drop_image(old);
                    }
                }
            }
            VoiceEvent::RemoveVideo(key) => {
                if let Some(handle) = self.popouts.remove(&key) {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                if let Some(image) = self.videos.remove(&key) {
                    let _ = window.drop_image(image);
                }
            }
            VoiceEvent::Devices(devices) => {
                self.audio_devices = devices;
            }
            VoiceEvent::AudioLevel(level) => self.audio_level = level,
            VoiceEvent::MutedSpeak => {
                self.notice = Some((t("settings.mutedSpeakWarning").into(), Instant::now()))
            }
            VoiceEvent::Error(error) => {
                self.error = Some(error);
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
        }
    }
}

impl Render for SionApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_chat_video();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.module_bounds.borrow_mut().retain(|k, _| {
                !k.starts_with("admin-account-")
                    && !k.starts_with("admin-server-room-")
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
                    && !k.starts_with("pending-file")
                    && !k.starts_with("remove-attachment-")
                    && !k.starts_with("retry-attachment-")
                    && !k.starts_with("draft-thumbnail-")
                    && !k.starts_with("draft-meta-")
                    && !k.starts_with("message-preview-")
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
            #[cfg(feature = "native-voice")]
            if !self.preview_mode {
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::AudioSettings(audio_settings));
            }
        }
        if !cx.has_active_drag() {
            self.drop_target = None;
        }
        let connected = matches!(self.connection, EtatConnexion::Connecte { .. });
        if !connected {
            self.emoji_picker = None;
        }
        let content = if connected {
            self.render_workspace(window, cx)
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
                    this.admin_outside(event.position, cx)
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.inline_pointer(event.position, window, cx);
                this.update_hover_pointer(event.position, cx);
                this.resize_move(event, window, cx);
                this.move_share(event, window, cx)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.inline_release(window, cx);
                    if this.resizing.take().is_some() || this.share_gesture.take().is_some() {
                        this.persist();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.inline_release(window, cx);
                    if this.resizing.take().is_some() || this.share_gesture.take().is_some() {
                        this.persist();
                    }
                }),
            )
            .size_full()
            .relative()
            .font_family(theme::body_font(&self.preferences))
            .line_height(relative(1.5))
            .text_size(px(self.preferences.font_size))
            .bg(self.palette.background)
            .text_color(self.palette.text)
            .on_action(cx.listener(|this, _: &CloseOverlay, window, cx| {
                if cx.stop_active_drag(window) {
                    this.drop_target = None;
                    cx.notify();
                } else {
                    this.act(UiAction::Close, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &gpui_component::input::Paste, window, cx| {
                if this.paste_attachment(window,cx) {cx.stop_propagation();cx.notify();}
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                this.act(UiAction::Sidebar, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                this.act(UiAction::Page(Page::Appearance), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.search.update(cx, |input, cx| input.focus(window, cx))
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
                    let value = key.unparse();
                    let conflict = [
                        ("mute", &this.preferences.mute_shortcut),
                        ("deafen", &this.preferences.deafen_shortcut),
                        ("push", &this.preferences.push_shortcut),
                    ]
                    .iter()
                    .any(|(other, combo)| *other != kind && crate::shortcuts::matches(key, combo));
                    if conflict
                        || matches!(value.as_str(), "ctrl-q" | "ctrl-b" | "ctrl-k" | "ctrl-,")
                    {
                        this.error = Some(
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
                        _ => this.preferences.push_shortcut = value,
                    }
                    this.recording_shortcut = None;
                    this.persist();
                    if !this.preview_mode {
                        this.backend
                            .dispatch(Action::Shortcuts(this.preferences.clone()));
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.is_held {
                    return;
                }
                if this.image_gallery.is_some()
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
            }))
            .capture_key_up(cx.listener(|this, event: &KeyUpEvent, window, cx| {
                if !this.shortcuts_active
                    && this.push_shortcut_held
                    && Keystroke::parse(&this.preferences.push_shortcut)
                        .is_ok_and(|key| key.key.eq_ignore_ascii_case(&event.keystroke.key))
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
        if self.admin.open && f32::from(window.viewport_size().width) < 700. {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(self.render_admin_panel(window, cx)),
            );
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
        } else if self.overlay.as_ref().is_some_and(
            |overlay| !matches!(&overlay.kind, OverlayKind::Page(page) if page.settings_panel()),
        ) {
            root = root.child(self.render_overlay(window, cx));
        }
        root = root.child(self.render_voice_hover(window, cx));
        if self.admin.dialog.is_some() && self.overlay.is_none() {
            root = root.child(self.render_admin_dialog(window, cx));
        }
        root = root.child(self.render_inline_floating(window, cx));
        root = root.child(self.render_member_menu(window, cx));
        root = root.child(self.render_emoji_picker(window, cx));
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
        if let Some(error) = &self.error {
            root = root.child(
                div()
                    .absolute()
                    .bottom_4()
                    .left_4()
                    .right_4()
                    .p_3()
                    .rounded_lg()
                    .bg(self.palette.error.opacity(0.3))
                    .text_color(rgb(0xffffff))
                    .flex()
                    .justify_between()
                    .gap_3()
                    .child(div().flex_1().child(error.clone()))
                    .child(self.button("dismiss-error", t("update.close"), UiAction::Close, cx)),
            );
        } else if let Some((message, since)) = &self.notice {
            if since.elapsed() < Duration::from_secs(5) {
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
                        .child(message.clone()),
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
                        .map(|f| (f.key.into(), json!(f.input.read(cx).value().to_string())))
                        .collect()
                })
                .unwrap_or_default();
            #[cfg(feature = "native-voice")]
            let (muted, deafened) = (self.voice.muted, self.voice.deafened);
            #[cfg(not(feature = "native-voice"))]
            let (muted, deafened) = (false, false);
            let mut interactions=json!({
                "hover":self.hovered_voice.as_ref().map(|(id,_)|id),"recording":self.recording_shortcut,"fields":fields,
                "member_menu":self.member_menu.as_ref().map(|menu| json!({"user":menu.user,"room":menu.room})),
                "muted":muted,"deafened":deafened,
                "composer":self.composer.read(cx).value().to_string(),
                "attachments":self.composer_files_status(),
                "frame":self.preview_render_count,
                "reply":self.reply,"edit":self.edit,"composer_target":self.pin_ui.composer_target,
                "audio_settings_active":self.audio_settings_active,
                "advanced":self.overlay.as_ref().filter(|o|matches!(o.kind,OverlayKind::Page(Page::About))).map(|o|json!({"data":o.data,"busy":o.request.is_some(),"error":o.error,"progress":o.success,"flags":o.flags})),
                "background_ticks":self.preview_background_ticks,"texture_reuses":self.preview_texture_reuses,
                "background_frames":self.background_frames.len(),
                "inline":self.inline_status(),
                "message_preview":self.overlay.as_ref().filter(|o|matches!(o.kind,OverlayKind::MessagePreview(_))).map(|o|json!({
                    "room":o.room,"event":o.target,"request":o.request,"error":o.error,
                    "ready":matches!(o.kind,OverlayKind::MessagePreview(Some(_))),
                })),
                "highlight":self.pin_ui.highlight.as_ref().map(|(event,_)|event),
                "pin_count":self.preferences.active_room.as_ref().and_then(|r|self.pins.get(r)).map(|r|r.len()),
                "gallery":self.image_gallery.as_ref().map(|g|json!({"index":g.index,"count":g.images.len(),"room":g.room})),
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
            interactions["video_import"]=self.chat_video_status(cx);
            let _=std::fs::write(self.backend.directory.join("preview-interactions.json"),interactions.to_string());
        }
        self.collect_backgrounds(window);
        root
    }
}

pub fn initialize(cx: &mut App) {
    cx.on_action(|_: &QuitApplication, cx| {
        cx.spawn(async move |cx| {
            let _ = cx.update(|cx| cx.quit());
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
    }
}
