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
#[cfg(feature = "native-voice")]
mod camera_strip;
mod chat;
mod chat_albums;
mod chat_video;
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
#[cfg(feature = "native-voice")]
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
#[cfg(feature = "native-voice")]
mod reconnection_card;
mod rich_text;
mod room_settings;
mod scroll;
mod settings;
mod settings_parity;
mod settings_kit;
mod settings_window;
mod share_options;
#[cfg(all(debug_assertions, feature = "native-voice"))]
mod share_preview;
#[cfg(all(debug_assertions, feature = "native-voice"))]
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
    /// Ancien formulaire générique de création d'Espace : le « + » du rail
    /// ouvre désormais `add_space`, mais la variante reste acceptée par
    /// `open_form` pour les surfaces historiques.
    #[allow(dead_code)]
    CreateSpace,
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
        // Lu par le rapport d'aperçu seulement (debug).
        #[cfg_attr(not(debug_assertions), allow(dead_code))]
        name: String,
    },
    Player(Arc<crate::media::Player>),
}

impl OverlayKind {
    /// Vrai si cette surface recouvre le chat et doit donc couper ses gestes.
    ///
    /// Le panneau Compte (`dialogs.rs:18`) est une colonne rendue **à côté**
    /// du chat, pas une modale : le chat reste utilisable panneau ouvert (dépôt
    /// de fichier, collage d'image, menu contextuel des messages). Toute autre
    /// variante (`Form`, `Image`, `Player`, aperçus, fenêtre Paramètres, page
    /// modale) est une vraie modale et bloque le chat. Match exhaustif volontaire : une
    /// nouvelle variante d'overlay doit décider explicitement de son camp.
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

#[derive(Clone)]
enum UiAction {
    ChatVideo,
    VideoAnalyze,
    VideoAutoImport,
    VideoInstall,
    VideoDownload,
    /// Joindre l'extrait choisi dans le découpeur de la vidéo du chat.
    VideoAttach,
    VideoQuality(u32),
    VideoBrowser(crate::ytdlp::Browser),
    VideoBrowserAdvanced,
    /// Ligne d'un profil dans le choix du navigateur (dossier trouvé).
    BrowserProfile(video_sites::BrowserFlow, crate::ytdlp::Browser, std::path::PathBuf),
    /// Case « Toujours utiliser ce profil pour ce site ».
    BrowserAlways(video_sites::BrowserFlow),
    /// « Changer » : rouvre le choix du navigateur.
    BrowserChange(video_sites::BrowserFlow),
    /// Paramètres → Outils : « Toujours » et « Oublier » d'un site.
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
    /// Ouvre le salon d'administration et ferme la fenêtre.
    AdminOpenRoom(String),
    /// Ouvre ou referme le formulaire de token d'inscription.
    AdminTokenForm,
    AdminTokenSubmit,
    /// « Inviter quelqu'un » : carte, durée, création, copie, mail, autre.
    AdminInvite,
    AdminInviteDuration(admin_menu::InviteDuration),
    AdminInviteCreate,
    AdminInviteCopy,
    AdminInviteMail,
    AdminInviteNew,
    /// Demandes d'invitation des membres : relire, créer le lien, refuser.
    AdminAsksRefresh,
    AdminAskLink(String),
    AdminAskRefuse(String),
    AdminAskRefuseCancel,
    AdminAskRefuseConfirm,
    /// Fenêtre d'un espace, « Pas encore de compte ? » : lien créé par un
    /// admin (créer, copier, mail, autre), ou demande d'un membre (envoyer,
    /// copier et envoyer le lien revenu, refaire une demande).
    SpaceInviteCreate,
    SpaceInviteCopy,
    SpaceInviteMail,
    SpaceInviteAgain,
    SpaceAskSend,
    SpaceAskCopy,
    SpaceAskMail,
    SpaceAskAgain,
    /// Formulaire de validation : coche ou décoche un espace.
    AdminApproveSpace(String),
    /// Déplie ou replie la liste des salons d'un espace coché.
    AdmissionUnfold(String),
    /// Coche ou décoche un salon.
    AdmissionRoom(String),
    /// Coche (`true`) ou décoche les salons affichés d'un espace.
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
        /// Son seul : lu dans la carte du message.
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
    /// Onglet Connexion (`false`) ou Inscription (`true`).
    LoginTab(bool),
    /// Gestes propres aux écrans d'entrée.
    Entry(login::EntryAction),
    RegisterNext,
    RegisterBack,
    /// Écran d'attente : revérifier la validation du compte.
    PendingCheck,
    PendingLogout,
    Send,
    /// Renvoi manuel d'un message en échec, avec sa transaction d'origine.
    RetryPending(String),
    Reply(String),
    /// Ouvre le fil lancé par ce message à la place du salon.
    OpenThread(String),
    /// Fil ouvert : retour au salon.
    CloseThread,
    /// Bouton Fils de l'en-tête : ouvre ou ferme la liste des fils.
    ThreadsMenu,
    /// Onglet de la liste des fils : « all », « followed » ou « unread ».
    ThreadFilter(&'static str),
    /// Suivre (`true`) ou ne plus suivre un fil, par son départ.
    FollowThread(String, bool),
    /// Bandeau d'éjection du vocal : rejoindre le salon quitté.
    KickReconnect,
    /// Bandeau d'éjection du vocal : le fermer.
    KickDismiss,
    Edit(String),
    CancelReply,
    /// Flèche « aller tout en bas » : recolle la vue au dernier message, marque
    /// le salon lu et éteint le point rouge (Tauri `MessageList.tsx`, clic).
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
    /// Valider le recadrage en cours (avatar, logo d'espace ou de salon).
    CropConfirm,
    /// Fermer l'éditeur de recadrage sans rien envoyer.
    CropCancel,
    /// Enregistrer l'image d'un salon (paramètres du salon).
    RoomAvatar(String),
    DismissVerification,
    /// Fermer le bandeau d'erreur global sans toucher aux autres surfaces.
    DismissError,
    Mute,
    Deafen,
    LeaveVoice,
    /// Abandonne la reprise vocale automatique sans quitter le salon.
    CancelVoiceReprise,
    JoinVoice(String),
    Share,
    /// Ouvre la fenêtre d'options de partage : `false` avant de démarrer,
    /// `true` en édition pendant un partage (⚙ ou menu ⋯).
    ShareOptions(bool),
    /// Replier / déplier « Réglages avancés » dans la fenêtre d'options.
    ShareOptionsAdvanced,
    /// Ouvrir une rubrique de la fenêtre Paramètres.
    SettingsSection(settings_window::SettingsSection),
    /// Fond de panneau dont la fenêtre Paramètres montre le détail.
    BackgroundScope(&'static str),
    /// Ouvrir la liste des salons du « Canal au démarrage ».
    DefaultChannelPicker,
    /// Fermer la fenêtre d'options (Annuler, clic dehors, Échap).
    ShareOptionsClose,
    /// « Démarrer le partage » ou « Appliquer » selon le mode d'ouverture.
    ShareOptionsConfirm,
    /// Écran choisi dans la fenêtre d'options (Windows seulement).
    ShareMonitor(usize),
    Camera,
    CameraDevice(String),
    CameraActivate,
    CameraRetry,
    CameraModalClose,
    /// Ouvre/referme le panneau d'effets dans l'aperçu (bouton ✦).
    CameraEffectsToggle,
    /// Entrée ✦ d'une tuile locale publiée : même modale, panneau ouvert.
    CameraEffectsOpen,
    CameraEffectTab(u8),
    /// Pas de 2 sur l'intensité du flou (4–24), clavier et boutons.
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
    /// Retire la touche d'une bascule de board (`toggle-sound`, `toggle-meme`).
    ClearShortcut(&'static str),
    /// Raccourci d'un son (`false`) ou d'un mème (`true`), board_shortcuts.rs.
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
    /// Volet Voix inline : une seule variante pour que le branchement reste
    /// d'une ligne dans `act`.
    VoicePanel(voice_panel::Commande),
    Preview(String, String),
    Save(String, String),
    /// Copie l'image affichée dans le presse-papiers système (url de média).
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
    /// Ouvre Paramètres → Audio sur la carte de transcription (le modèle se
    /// choisit et se télécharge là, jamais par un sélecteur dans le panneau).
    OpenTranscriptionSettings,
    /// Onglet du module Transcription : `false` = Direct, `true` = Historique.
    TranscriptTab(bool),
    /// Ouvre un détail historique (`Some(id)`, id vide = anciennes lignes sans
    /// session) ou revient à la liste (`None`).
    TranscriptView(Option<String>),
    /// Relance la demande d'historique après un échec, avec un nouvel id.
    TranscriptRetry,
    /// « Terminer » : ouvre la confirmation, qui fige la session visée.
    TranscriptEndAsk,
    /// Referme la confirmation sans rien envoyer.
    TranscriptEndCancel,
    /// « Terminer pour tous » confirmé : fin de session pour tous les
    /// participants, revérifiée au clic.
    TranscriptEndForAll,
    /// Mises à jour du client (update_banner.rs).
    UpdateCheck,
    UpdateInstall,
    UpdateLater,
    /// Modale des notes de la version proposée.
    UpdateNotes,
    UpdateNotesClose,
    /// Croix de la bulle d'annonce d'une nouvelle version.
    UpdateBubbleClose,
    /// Oublie le lien d'invitation qui attend la connexion.
    PendingLinkForget,
    /// Page GitHub de la release, dans le navigateur.
    UpdateReleasePage,
    UpdateBeta(bool),
    /// Centre de téléchargements (downloads.rs).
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
    /// « Enregistrer sous… » : dialogue natif, puis la ligne du centre.
    SaveAs(String, String),
    /// Intention micro du module Transcription, revérifiée au clic.
    TranscriptMic(bool),
    /// « Rejoindre » du ruban du chat : la cible est revérifiée avant
    /// d'ouvrir le module et d'armer le micro.
    TranscriptBannerJoin {
        room: String,
        session: Option<String>,
    },
    /// Ferme le ruban localement jusqu'à la prochaine invitation/session.
    TranscriptBannerDismiss(String),
    /// Relance le compte-rendu après un échec, sur la cible conservée au clic.
    TranscriptSummaryRetry,
    /// Republication d'un résumé local dont l'envoi dans le salon de session
    /// a échoué (le résultat local reste lisible).
    TranscriptSummaryRepublish,
    /// Ouvre ou referme la carte du compte-rendu lié à la session regardée.
    TranscriptSummaryView(bool),
    /// Copie le vrai résultat ; sans résultat réel, l'action ne fait rien.
    TranscriptSummaryCopy,
    /// Enregistre la session affichée en Markdown local, résumé inclus.
    TranscriptExport,
    /// « Retirer ma participation » : confirmation puis file de mes ids.
    TranscriptDeleteMine,
    /// « Supprimer la session » (starter, PL 100 seulement).
    TranscriptDeleteAll,
    /// Confirme le mode en attente de confirmation.
    TranscriptDeleteConfirm,
    /// Referme la confirmation sans rien supprimer.
    TranscriptDeleteCancel,
    /// Reprend une file arrêtée (403 ou échec d'étape), après relecture.
    TranscriptDeleteResume,
    /// Referme la carte ; pendant une génération, l'abandon l'annule.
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
    /// Découpeur audio du formulaire d'ajout de son (lot 3B).
    ImportTrimPlay,
    /// Zoom du découpeur : 1 plus près, −1 plus loin, 0 toute la source.
    ImportTrimZoom(i8),
    /// Curseur du découpeur, en dixièmes de seconde (±1, ±10 avec Maj).
    ImportTrimNudge(i32),
    ImportTrimSnap,
    ImportTrimLock,
    ImportTrimFixStart,
    ImportTrimFixEnd,
    ImportTrimTest,
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    Popout(String),
    /// Partage affiché seul, sur fond noir, avec `None` pour refermer.
    #[cfg(feature = "native-voice")]
    ShareFullscreen(String),
    /// Partage dans une petite fenêtre toujours au-dessus.
    #[cfg(feature = "native-voice")]
    Pip(String),
    /// Incrustation système de plusieurs partages (mode mosaïque, ou réunion).
    #[cfg(feature = "native-voice")]
    PipMany(Vec<String>),
    /// Incrustation système de plusieurs flux avec un focus explicite :
    /// une seule fenêtre, resynchronisée quand la sélection change.
    #[cfg(feature = "native-voice")]
    PipManyFocus {
        keys: Vec<String>,
        focus: Option<String>,
    },
    /// Afficher la réunion caméras + partages dans Sion (carte interne),
    /// éventuellement en agrandissant un flux.
    #[cfg(feature = "native-voice")]
    MeetingShow(Option<String>),
    /// Passer la réunion dans le PiP système (même fenêtre ensuite).
    #[cfg(feature = "native-voice")]
    MeetingSystem,
    /// Revenir de la réunion système vers la carte interne.
    #[cfg(feature = "native-voice")]
    MeetingInternal,
    /// Fermer la réunion et rendre les flux au chat.
    #[cfg(feature = "native-voice")]
    MeetingClose,
    /// Depuis un panneau : ouvrir la carte interne, ou refermer la réunion.
    #[cfg(feature = "native-voice")]
    MeetingToggleMode,
    /// Cocher/décocher un flux sans jamais vider la sélection.
    #[cfg(feature = "native-voice")]
    MeetingToggle(String),
    /// Ne garder qu'un flux, agrandi.
    #[cfg(feature = "native-voice")]
    MeetingOnly(String),
    /// Basculer « tous les flux (suivre les arrivées) ».
    #[cfg(feature = "native-voice")]
    MeetingAll,
    /// Agrandir un flux, ou `""` pour la grille explicite.
    #[cfg(feature = "native-voice")]
    MeetingFocus(String),
    /// Ouvrir/fermer le sélecteur de flux.
    #[cfg(feature = "native-voice")]
    MeetingPick,
    /// Agrandir une caméra dans sa surface dédiée.
    #[cfg(feature = "native-voice")]
    CameraEnlarge(String),
    /// Refermer la caméra agrandie (croix, voile, Échap).
    #[cfg(feature = "native-voice")]
    CameraCloseEnlarged,
    /// Masquer l'image d'un partage en gardant son son.
    #[cfg(feature = "native-voice")]
    HideShare(String),
    /// Fermer la fenêtre d'espace ouverte.
    CloseSpaceDialog,
    /// Ouvrir la modale « Ajouter un Espace ».
    AddSpace,
    /// Basculer entre « Rejoindre » (`false`) et « Créer » (`true`).
    AddSpaceTab(bool),
    /// Cocher/décocher un réglage de la modale (public, migrations).
    AddSpaceFlag(&'static str),
    /// Cocher/décocher un salon à rattacher.
    AddSpaceRoom(String),
    /// Choisir/remplacer le logo en brouillon.
    AddSpaceLogo,
    /// Rejoindre ou créer l'Espace de l'onglet actif.
    AddSpaceSubmit,
    /// Rejoindre les salons cochés dans « Choisir des salons ».
    JoinSelected,
    /// Ouvrir la fenêtre d'espace sur l'onglet demandé : (espace, onglet).
    SpaceDialog(String, String),
    /// « Inviter quelqu'un sans compte » : onglet Membres, bloc en tête.
    SpaceNewcomer(String),
    /// Ouvrir « Choisir des salons » pour cet espace.
    SpaceBrowse(String),
    /// Cocher/décocher un réglage de création de salon d'espace.
    SpaceRoomFlag(&'static str),
    /// Quitter avec les salons (`true`) ou seulement l'espace (`false`).
    SpaceLeaveMode(bool),
    /// Conservation illimitée dans l'onglet.
    SpaceConservationUnlimited,
    /// Bannir au lieu d'expulser un membre de la bibliothèque.
    SpaceLibraryBan,
    /// Copier le lien d'invitation d'un espace.
    CopyInvite(String),
    /// Partage précédent / suivant en vue unique.
    #[cfg(feature = "native-voice")]
    ShareStep(i32),
    /// Afficher le panneau de partage en flottant dans Sion.
    #[cfg(feature = "native-voice")]
    ShareFloat,
    /// Couper le son d'un partage spécifique.
    #[cfg(feature = "native-voice")]
    SetShareMute(String, bool),
    /// Régler le volume d'un partage spécifique.
    #[cfg(feature = "native-voice")]
    SetShareVolume(String, f32),
    /// Ouvrir les paramètres d'un salon sur l'onglet demandé : (salon, onglet).
    RoomDialog(String, String),
    /// Ouvrir la confirmation de départ du salon (menu contextuel).
    RoomLeavePrompt(String),
    /// Marquer un salon comme lu depuis son menu contextuel.
    MarkRoomRead(String),
    /// Copier le lien d'un salon et l'enregistrer pour le vérificateur.
    RoomCopyLink(String),
    /// Règle d'accès choisie : `public`, `restricted` ou `invite`.
    RoomAccessChoice(&'static str),
    /// Visibilité de l'historique choisie.
    RoomHistoryChoice(&'static str),
    /// Seuil de permission modifié : (clé, niveau).
    RoomThreshold(&'static str, i64),
    /// Niveau d'un membre modifié : (identifiant, niveau).
    RoomMemberRole(String, i64),
    /// Conservation illimitée dans l'onglet Conservation du salon.
    RoomConservationUnlimited,
    /// Afficher ou refermer la confirmation de départ (onglet Avancé).
    RoomLeaveConfirm(bool),
    /// Afficher ou refermer la confirmation d'activation du chiffrement.
    RoomEncryptionPrompt(bool),
    /// Confirmer l'activation du chiffrement (irréversible).
    RoomEncryptionConfirm,
    /// Retirer l'adresse publiée du salon (onglet Accès).
    RoomAliasRemove,
    /// Ouvrir la confirmation de nettoyage des conversations privées vides.
    CleanDms,
    /// Confirmer le nettoyage, ou l'annuler.
    CleanDmsConfirm,
    CleanDmsCancel,
}

/// État de glissement pour le déplacement de l'image agrandie.
struct ImagePanDrag {
    start_pos: Point<Pixels>,
    start_scroll: Point<Pixels>,
    moved: bool,
}

struct PendingMessage {
    room: String,
    transaction: String,
    text: String,
    /// Message auquel celui-ci répond : conservé pour qu'un renvoi après
    /// coupure garde exactement la même cible que l'envoi initial.
    reply: Option<String>,
    edit: Option<String>,
    /// Départ du fil où va le message (`m.thread`), connu à l'envoi : le
    /// fil ouvert l'y affiche et le mode « Fils à part » le retire du
    /// salon. Un renvoi garde le même fil.
    thread: Option<String>,
    error: Option<String>,
    server_event: Option<String>,
    /// Heure de l'envoi (ms) : place et regroupe la bulle comme un message.
    created: i64,
}

/// Champs d'un renvoi, identiques à l'envoi initial : (room, text, reply,
/// edit, transaction). Pur, donc vérifiable sans fenêtre GPUI.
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

/// Renvoi d'un message en échec : même transaction (le moteur est idempotent,
/// un doublon éventuel est fusionné), donc jamais de seconde ligne.
/// Texte du bandeau d'éjection, comme Tauri : « Kick par Camille — raison ».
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

/// Taille d'un cran de `charger_historique`. Un fil plus court ne remplit
/// pas la vue : il n'y a rien à faire défiler, donc le défilement vers le
/// haut ne demandera jamais la suite. Un MP qui ne connaissait que son
/// dernier poke restait ainsi figé dessus, les précédents jamais chargés.
const HISTORY_FILL: usize = 30;

/// Le salon ouvert doit-il remonter son historique sans attendre de
/// défilement ? Oui s'il n'a pas encore de fil, ou s'il a moins d'un cran de
/// messages alors que le serveur en a d'autres.
fn wants_history(timeline: Option<&FilSalon>) -> bool {
    timeline.is_none_or(|t| t.a_plus && t.messages.len() < HISTORY_FILL)
}

/// Le plus ancien message du fil : repère de la remontée automatique.
fn oldest_message(timeline: Option<&FilSalon>) -> Option<String> {
    timeline
        .and_then(|timeline| timeline.messages.first())
        .map(|message| message.event_id.clone())
}

/// La remontée précédente de ce salon a-t-elle ajouté un message plus
/// ancien ? Vrai aussi quand rien n'a encore été demandé pour ce salon.
fn history_fill_progressed(
    last: Option<&(String, Option<String>)>,
    room: &str,
    oldest: &Option<String>,
) -> bool {
    last.is_none_or(|(filled, from)| filled != room || from != oldest)
}

/// Marque le message en échec sans jamais dupliquer sa ligne : `true` quand un
/// envoi en cours correspondait (sinon l'erreur reste globale).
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

/// Effet d'un `Event::Connection` sur le formulaire de connexion : renvoie
/// `(restoring, restauration)`. Une reprise de session garde `restoring` vrai
/// pendant « Connexion » (`restauration` alimente le bandeau de reconnexion) ;
/// le `Deconnecte` initial du watch, identique à celui d'un profil vierge, ne
/// l'éteint pas — c'est `Event::RestoreFinished` qui tranche.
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

/// Une session qui passe à « Connecté » existait-elle déjà ? Oui si Sion la
/// reprend au lancement ou retrouve le réseau ; non si l'on vient d'entrer.
pub(crate) fn session_connue(reprise_avant: bool, session_avant: bool) -> bool {
    reprise_avant || session_avant
}

/// Fin de `Action::Restore` : sans session reprise (profil vierge) le
/// formulaire redevient actif. Avec session, `restoring` reste au `watch` :
/// ses `Connexion`/`Connecte` peuvent arriver avant ou après cet événement.
pub(crate) fn reprise_terminee(restoring: bool, resumed: bool) -> bool {
    restoring && resumed
}

pub struct SionApp {
    admin: admin_menu::AdminState,
    #[cfg(debug_assertions)]
    preview_render_count: u64,
    /// Aperçu : actions de raccourcis de boards exécutées (harnais).
    #[cfg(debug_assertions)]
    preview_board_shortcut_log: Vec<String>,
    #[cfg(debug_assertions)]
    preview_background_ticks: u64,
    #[cfg(debug_assertions)]
    preview_texture_reuses: u64,
    accent_picker: Entity<gpui_component::color_picker::ColorPickerState>,
    background_players: HashMap<String, Arc<crate::media::Player>>,
    /// Écran verrouillé ou éteint d'après `screen_state` : le fond animé
    /// s'y arrête.
    screen_away: bool,
    /// Dernier état appliqué aux fonds animés, pour ne journaliser que les
    /// changements.
    backgrounds_playing: bool,
    background_frames: HashMap<String, Arc<RenderImage>>,
    background_requests: HashSet<String>,
    background_seen: HashSet<String>,
    resizing: Option<desktop::ResizeSession>,
    share_gesture: Option<shares::ShareGesture>,
    /// Réunion caméras + partages : état unique, catalogue et carte interne.
    #[cfg(feature = "native-voice")]
    meeting: meeting::MeetingState,
    #[cfg(feature = "native-voice")]
    meeting_gesture: Option<meeting::MeetingGesture>,
    #[cfg(feature = "native-voice")]
    meeting_focus: FocusHandle,
    /// Flux suspendus par le budget réseau : les pixels sont partis, le flux
    /// reste au catalogue et dans la sélection. Effacé à la première frame
    /// reçue (reprise) ou au retrait réel.
    #[cfg(feature = "native-voice")]
    suspended_streams: HashSet<String>,
    /// Dernière demande `set_video_view` poussée au moteur : (salon, focus,
    /// visibles). Comparée avant envoi, la demande n'est jamais recalculée et
    /// renvoyée à chaque trame.
    #[cfg(feature = "native-voice")]
    video_view_sent: RefCell<Option<(String, Option<String>, Option<Vec<String>>)>>,
    /// Nombre d'envois réels, pour que le harnais prouve l'absence de renvoi
    /// par frame.
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    video_view_pushes: std::cell::Cell<u32>,
    hovered_voice: Option<(String, Bounds<Pixels>)>,
    member_menu: Option<member_menu::MemberMenu>,
    /// Menu de message, phases « liste » puis « confirmation de suppression »
    /// ancrées au même point du clic droit (Tauri `Message.tsx`).
    message_menu: Option<message_menu::MessageMenu>,
    member_volume: Entity<SliderState>,
    audio_sliders: [Entity<SliderState>; 2],
    background_sliders: [Entity<SliderState>; 7],
    startup_room_applied: bool,
    hover_epoch: u64,
    /// Fin de la pulsation autour des invitations d'Espace en attente.
    invite_pulse_until: Option<std::time::Instant>,
    /// La première liste de la session a déjà fait pulser les invitations.
    invite_pulse_primed: bool,
    hover_closing: bool,
    hover_pointer: Point<Pixels>,
    recording_shortcut: Option<&'static str>,
    /// Fenêtre de capture du raccourci d'un son ou d'un mème.
    board_shortcut_capture: Option<board_shortcuts::Capture>,
    /// Actions refusées par le système (touche prise ailleurs).
    refused_shortcuts: Vec<String>,
    /// Son ou mème dont la suppression est demandée : son raccourci part
    /// quand la board relue ne le contient plus.
    board_delete_pending: Option<(Option<String>, String)>,
    account_subscription: Option<Subscription>,
    module_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    drop_target: Option<desktop::DropTarget>,
    /// Geste de disposition, focus des modules et carte de glisser.
    disposition: desktop::DispositionState,
    backend: Arc<Backend>,
    preferences: Preferences,
    palette: Palette,
    connection: EtatConnexion,
    rooms: Vec<Salon>,
    server_navigation: Option<sion_matrix::NavigationAdministration>,
    timelines: HashMap<String, FilSalon>,
    /// Partage actuellement affiché en plein écran, s'il y en a un.
    fullscreen_share: Option<String>,
    /// Caméra agrandie dans sa surface dédiée, refermée par Échap.
    #[cfg(feature = "native-voice")]
    camera_expanded: Option<String>,
    /// Glissement en cours pour déplacer l'image agrandie dans la visionneuse.
    image_drag: Option<ImagePanDrag>,
    /// Menu contextuel d'un espace : identifiant et position du clic droit.
    space_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    /// Menu contextuel d'un salon : identifiant (« @dm » pour l'onglet MP) et
    /// position du clic droit.
    room_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    /// Fenêtre « Paramètres du salon » : salon visé et onglet ouvert.
    room_dialog: Option<room_settings::RoomDialog>,
    /// Conversations privées vides proposées au départ (onglet MP).
    clean_dms: Option<Vec<serde_json::Value>>,
    /// Requête en vol pour cette liste.
    clean_dms_request: Option<u64>,
    /// Fenêtre « Gérer l'Espace » : espace visé et onglet ouvert.
    space_dialog: Option<spaces::SpaceDialog>,
    /// Modale « Ajouter un Espace » (bouton + du rail).
    add_space: Option<add_space::AddSpaceDialog>,
    /// Annuaire et champ « Rejoindre » de Découvrir et de l'assistant.
    directory: Option<directory::Directory>,
    /// Fenêtre d'options de partage d'écran (modal Tauri) : ouverte avant de
    /// démarrer, ou pendant un partage via ⚙ / le menu ⋯ avec « Appliquer ».
    share_options: Option<share_options::ShareOptions>,
    /// Compteurs d'aperçu : « Démarrer » et « Appliquer » réellement cliqués.
    share_confirmed: u32,
    share_applied: u32,
    /// Fenêtre « Choisir des salons », ouverte depuis l'onglet Salons.
    space_browse: Option<String>,
    /// Salons découverts pour la fenêtre de sélection, et sélection en cours.
    space_rooms: Option<(String, serde_json::Value)>,
    space_pending: bool,
    space_request: Option<(u64, String)>,
    space_selection: std::collections::HashSet<String>,
    /// Entrées dans un Espace en cours (salons communs rejoints d'office).
    space_entries: Vec<space_entry::SpaceEntry>,
    /// Adhésions à un Espace dont la réussite lance cette entrée.
    space_entry_after: HashMap<u64, String>,
    /// Demandes d'accès envoyées depuis « Choisir des salons » : requête et
    /// salon, pour le libellé « Envoi… ».
    space_knock_requests: HashMap<u64, String>,
    /// Adhésion groupée en cours : requête et état du bouton.
    space_join_request: Option<u64>,
    space_join_pending: bool,
    /// Erreurs par salon renvoyées par le moteur, une ligne chacune.
    space_join_error: Option<String>,
    /// Salons rejoints par cette fenêtre, pour « Déjà rejoint » avant synchro.
    space_joined_rooms: std::collections::HashSet<String>,
    /// Champ de recherche de la fenêtre « Choisir des salons ».
    space_search: Entity<InputState>,
    /// Partages dont on a masqué l'image en gardant le son.
    hidden_shares: std::collections::HashSet<String>,
    /// Partage affiché quand on n'est pas en mosaïque.
    share_index: usize,
    /// Incrustations (PiP) ouvertes, distinctes des fenêtres détachées : sans
    /// ça les deux boutons se disputaient la même entrée et le second clic se
    /// contentait de ramener la première fenêtre.
    pips: HashMap<String, gpui::WindowHandle<popout::VideoPopout>>,
    /// Flux focalisé par un double-clic dans une incrustation : la demande de
    /// vue le porte au budget pour qu'un flux suspendu choisi dans le PiP
    /// puisse être réadmis, sans boucle de rendu.
    pip_focus: Option<String>,
    /// Rectangle à l'écran de chaque tuile de partage, relevé au rendu : c'est
    /// lui qui convertit la position de la souris en coordonnées normalisées.
    share_bounds:
        std::cell::RefCell<HashMap<String, Rc<std::cell::RefCell<Option<Bounds<Pixels>>>>>>,
    /// Dernier envoi de position : on plafonne à ~20 par seconde, un partage
    /// n'a pas besoin de mieux et le canal n'aime pas les rafales.
    cursor_sent: std::cell::Cell<Option<Instant>>,
    /// Un handle de défilement par surface, gardé d'un rendu à l'autre : un
    /// handle neuf à chaque frame perdrait l'offset et ferait sauter la barre.
    /// En `RefCell` pour que la barre se pose depuis un rendu `&self`.
    scrolls: std::cell::RefCell<HashMap<String, ScrollHandle>>,
    /// Horodatage du lancement : sans repère de lecture persisté, on ne compte
    /// que ce qui arrive après, jamais tout l'historique rechargé.
    started_at: i64,
    details: HashMap<String, Arc<DetailsSalon>>,
    selecting_rooms: HashSet<String>,
    receipts: HashMap<String, LecturesSalon>,
    pins: HashMap<String, Arc<Vec<pins::PinRow>>>,
    pin_ui: pins::PinUi,
    transcripts: HashMap<String, Vec<sion_matrix::EvenementSion>>,
    /// État d'interface du module Transcription, réinitialisé au changement de
    /// salon vocal : onglet, détail regardé et confirmation de fin.
    transcript_tab_history: bool,
    transcript_viewed: Option<String>,
    transcript_ui_room: Option<String>,
    transcript_end_confirm: bool,
    transcript_end_room: Option<String>,
    update: update_banner::UpdateState,
    /// Liens d'invitation reçus du système (incoming_links.rs).
    incoming_links: incoming_links::IncomingLinks,
    /// Centre de téléchargements (downloads.rs).
    downloads: downloads::Downloads,
    /// Session visée par « Terminer » : une fin ou un changement de session
    /// referme la confirmation, même quand le salon vocal n'a pas changé.
    transcript_end_session: Option<String>,
    /// Invitation (ou session active) dont le ruban du chat a été fermé
    /// localement ; une nouvelle clé le fait réapparaître.
    transcript_banner_dismissed: Option<String>,
    /// Disponibilité du modèle ASR, calculée par le même résolveur que les
    /// Paramètres/le worker et mémorisée par (preset, chemin).
    transcription_ready: std::cell::RefCell<Option<(String, bool)>>,
    transcript_history: transcripts::TranscriptHistory,
    /// Compte-rendu local : id réservé, cible (compte/salon/session) et
    /// résultat lié à la session regardée.
    transcript_summary: transcript_summary::TranscriptSummary,
    /// Retour visuel de l'export Markdown local de la session affichée.
    transcript_export: transcript_export::TranscriptExport,
    /// Suppression de session : pouvoir, faits lus, file(s) persistée(s),
    /// confirmation et attente de limite serveur.
    transcript_delete: transcripts::TranscriptDelete,
    /// Pouvoir simulé des fixtures de suppression (aperçu uniquement).
    #[cfg(debug_assertions)]
    preview_delete_power: i64,
    /// Id dont la prochaine redaction simulée renvoie 429 une fois.
    #[cfg(debug_assertions)]
    preview_delete_rate: Option<String>,
    /// Salons de session tombstonés (vu ou supprimé par moi) : jamais
    /// relistés dans l'historique, même avant le prochain `Event::Rooms`.
    transcript_supprimes: HashSet<String>,
    typing: HashMap<String, Vec<String>>,
    message_documents: HashMap<String, (String, Arc<markdown::mdast::Node>)>,
    /// Sondages dont la fermeture automatique est déjà planifiée.
    poll_deadlines: HashSet<String>,
    /// Un glisser-déposer de fichiers survole la zone de conversation.
    drop_paths: bool,
    trust: Option<EtatVerification>,
    composer: Entity<TextareaState>,
    /// Saisie du fil ouvert dans le module Fils.
    /// Module Fils : liste des fils du salon ou fil ouvert.
    thread_panel: threads::ThreadPanel,
    /// Liste flottante de mentions et de smileys du composeur.
    autocomplete: autocomplete::Autocomplete,
    /// Abonnement à l'interception des touches de cette liste.
    autocomplete_keys: Option<Subscription>,
    files: composer_files::ComposerFiles,
    search: Entity<InputState>,
    member_search: Entity<InputState>,
    member_request: Option<String>,
    members_fingerprint: u64,
    members_rows: Vec<panels::MemberRow>,
    members_list: ListState,
    /// Handles bornés des quatre bandes horizontales et des quatre colonnes
    /// verticales de membres. Un handle recréé à chaque rendu perdrait
    /// l'offset, et une clé par filtre laisserait fuiter des entrées.
    members_band: [ScrollHandle; 4],
    members_columns: [UniformListScrollHandle; 4],
    board_search: [Entity<InputState>; 2],
    board_lists: [ListState; 2],
    board_library: Option<board_library::Library>,
    board_layout_keys: [u64; 2],
    emoji_search: Entity<InputState>,
    gif_search: Entity<InputState>,
    /// Rubrique affichée dans la fenêtre Paramètres, gardée pour la session.
    settings_section: settings_window::SettingsSection,
    /// Fond de panneau détaillé sous les vignettes (Apparence).
    settings_background_scope: &'static str,
    /// Recherche de la navigation des Paramètres.
    settings_search: Entity<InputState>,
    /// Liste des salons du « Canal au démarrage », ouverte par le champ.
    default_channel_open: bool,
    /// Recherche de cette liste, affichée au-delà de quinze salons.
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
    /// Une session était enregistrée au lancement : pendant sa reprise,
    /// l'écran d'ouverture remplace le formulaire de connexion.
    saved_session: bool,
    /// Une session Matrix existe (connectée, ou reprise hors ligne) : le
    /// bandeau remplace alors le toast pour les erreurs de synchro.
    session_ouverte: bool,
    /// Identité (utilisateur, appareil) retenue quand `Connecte` n'est plus
    /// vrai : l'espace de travail reste affiché pendant une coupure réseau.
    compte: Option<(String, String)>,
    /// Compte géré sur la page de son serveur (OAuth) : Sion n'a pas de mot
    /// de passe à changer ni à redemander.
    browser_account: bool,
    /// Règles de mot de passe du serveur de la session.
    password_policy: sion_matrix::PolitiqueMotDePasse,
    login_busy: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    form_subscriptions: Vec<Subscription>,
    /// Abonnements des champs de la fenêtre « Paramètres du salon » : la
    /// saisie doit rafraîchir l'état du bouton Enregistrer.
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
    /// Salon effectivement lu pour la board affichée, et rechargement déjà
    /// programmé : un ajout ou une suppression faits ailleurs y arrivent par
    /// la synchro (fil du salon), pas par l'événement Sion de l'ajout local.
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
    /// Médias en échec récents : redemandés après le cooldown du moteur, ou
    /// immédiatement après un retour du réseau.
    image_failed: crate::image_cache::Failures,
    /// Aperçus de lien en échec récents (TTL court, comme Tauri).
    link_preview_failed: crate::image_cache::Failures,
    notice: Option<(String, Instant)>,
    /// Éjection du vocal : (salon, « Kick par … — raison »), gardée jusqu'à
    /// « Reconnecter », la croix ou un retour en vocal.
    voice_kick: Option<(String, String)>,
    /// Bandeau d'erreur global. Le poser par `set_error`, qui ouvre une
    /// nouvelle génération : le même message reposé relance son minuteur.
    error: Option<String>,
    error_generation: u64,
    /// Génération et message que le minuteur de disparition suit déjà.
    error_timer: Option<(u64, String)>,
    /// Souris sur la carte : la disparition est suspendue le temps de lire.
    error_hovered: bool,
    /// Aperçu : la disparition n'a lieu que si le harnais fixe un délai.
    #[cfg(debug_assertions)]
    error_dismiss_ms: Option<u64>,
    /// Notice dont le repaint de fin (5 s) est déjà programmé.
    notice_repaint: Option<Instant>,
    last_typing: Instant,
    opening_media: Option<u64>,
    player_gain: f32,
    /// Titre de la fenêtre du lecteur : le nom du fichier, pas celui du cache.
    player_title: Option<String>,
    player_image: Option<Arc<RenderImage>>,
    inline: Option<inline_player::InlinePlayer>,
    inline_drag: Option<inline_player::SeekDrag>,
    chat_width: f32,
    /// Un message d'un autre est arrivé alors que la vue était remontée : le
    /// point rouge de la flèche « aller tout en bas » (Tauri
    /// `nonLusEnDessous`). Effacé en revenant en bas ou en cliquant la flèche.
    chat_new_below: bool,
    previous_overlay: Option<Overlay>,
    image_viewer_scroll: ScrollHandle,
    image_gallery: Option<image_viewer::Gallery>,
    /// Copie d'image en cours ou confirmée : (requête, url, confirmée). La
    /// confirmation expire après 1500 ms, comme la lightbox Tauri.
    image_copy: Option<(u64, String, bool)>,
    /// Éditeur de recadrage d'image (avatar, logo d'espace ou de salon).
    crop: Option<image_cropper::CropSession>,
    /// Curseur de zoom de l'éditeur de recadrage.
    crop_zoom: Entity<SliderState>,
    preview_mode: bool,
    /// Harnais L7b : applique la garde d'admission du moteur aux frames
    /// synthétiques, pour prouver qu'une image suspendue est refusée.
    #[cfg(debug_assertions)]
    preview_engine_gate: bool,
    preview_label: bool,
    board_sliders: [Entity<SliderState>; 2],
    edit_gain: Entity<SliderState>,
    /// Découpeur audio de l'ajout de son : région et curseur sont la source de
    /// vérité des bornes publiées (les champs texte ne sont qu'un miroir).
    import_trim: Option<audio_trim::Trimmer>,
    /// Enveloppe de pics de la source stagée courante et la clé qui la décrit.
    import_trim_peaks: Option<(String, Arc<audio_trim::PeakEnvelope>)>,
    /// Clé de la source dont l'enveloppe est en cours de décodage.
    import_trim_source: Option<String>,
    /// Annulation du décodage des pics (armé au changement de source).
    import_trim_stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Erreur de décodage de la forme d'onde (l'audio reste publiable).
    import_trim_error: Option<String>,
    /// Frise d'images d'une vidéo de mème (source, images à intervalles
    /// réguliers), au-dessus de la vue d'ensemble du découpeur.
    import_trim_frames: Option<(String, Vec<Arc<RenderImage>>)>,
    /// Écran du découpeur de mème : image au curseur au repos, image courante
    /// pendant la lecture (même texture réutilisée), dernière image à l'arrêt.
    import_video_image: Option<Arc<RenderImage>>,
    import_still_seq: u64,
    /// Champs « Début » et « Fin » du relevé du découpeur, et leurs
    /// abonnements (Entrée, sortie du champ).
    import_trim_inputs: Option<(Entity<InputState>, Entity<InputState>)>,
    import_trim_input_subscriptions: Vec<Subscription>,
    /// Appui en cours dans la piste : la loupe ne s'ouvre que s'il dure.
    import_trim_press: u64,
    /// Préécoute locale en cours : plage, horloge et drapeau d'arrêt.
    import_audition: Option<board_import::ImportAudition>,
    import_audition_seq: u64,
    board_voice_tab: bool,
    board_can_upload: bool,
    /// Formulaire Voix inline de la Soundboard (aucune modale).
    voice_panel: voice_panel::VoicePanel,
    shortcuts_active: bool,
    push_shortcut_held: bool,
    connected_at: i64,
    profile_name: Option<String>,
    profile_avatar: Option<String>,
    /// Avatar en cours de préparation/téléversement (opacité + garde du clic).
    avatar_uploading: bool,
    /// Nom d'affichage en cours d'enregistrement.
    name_saving: bool,
    /// Bannière en cours de téléversement.
    banner_uploading: bool,
    /// Message inline du panneau Compte : `(succès, texte)`.
    account_notice: Option<(bool, String)>,
    /// Mot de passe conservé le temps de la fenêtre QR pour régénérer un code.
    login_qr_password: Option<String>,
    /// Assistant d'accueil après une inscription.
    onboarding: Option<onboarding::Onboarding>,
    /// Mot de passe d'une inscription en cours : il ouvre l'assistant dès
    /// que la session est connectée, puis n'est plus gardé.
    pending_onboarding: Option<onboarding::HeldPassword>,
    /// Appareils présents avant le QR : la sonde cherche le nouveau téléphone.
    login_qr_baseline: Option<Vec<String>>,
    /// Nom du téléphone détecté par la sonde (« “X” est connecté »).
    login_qr_connected: Option<String>,
    /// La bannière de vérification est dépliée (demande entrante).
    verification_expanded: bool,
    /// L'utilisateur a masqué la bannière pour cette demande.
    verification_dismissed: bool,
    last_space: Option<String>,
    expanded_voice_rooms: HashSet<String>,
    history_loading: Option<String>,
    /// Salon dont le dernier chargement d'historique a échoué : plus de
    /// remontée automatique avant d'y revenir, sinon une boucle d'erreurs.
    history_failed: Option<String>,
    /// Salon et plus ancien message connus à la dernière remontée
    /// automatique. La suivante n'est demandée que si celle-ci a ajouté un
    /// message plus ancien : un salon vocal fait de milliers d'événements
    /// d'appel et de quelques messages était sinon remonté jusqu'à sa
    /// création dès l'ouverture. Comme `demandeA` côté Tauri, mais les
    /// messages reçus en direct ne relancent rien.
    history_fill_from: Option<(String, Option<String>)>,
    qr_request: Option<u64>,
    verification_qr: Option<Arc<RenderImage>>,
    login_qr: Option<Arc<RenderImage>>,
    #[cfg(feature = "native-voice")]
    voice: crate::voice::VoiceSnapshot,
    #[cfg(feature = "native-voice")]
    videos: HashMap<String, Arc<RenderImage>>,
    /// Modale d'aperçu privé : seule surface qui montre la capture locale.
    #[cfg(feature = "native-voice")]
    camera_modal: Option<camera_preview::CameraModal>,
    /// Image convertie de la dernière `PreviewFrame`, jamais dans `videos`.
    #[cfg(feature = "native-voice")]
    camera_image: Option<Arc<RenderImage>>,
    #[cfg(feature = "native-voice")]
    camera_devices: Vec<crate::camera::CameraDevice>,
    #[cfg(feature = "native-voice")]
    camera_devices_loading: bool,
    /// Une seule logique d'effets pour l'aperçu et les Paramètres : version
    /// croissante, configuration appliquée et édition en cours.
    camera_effects: crate::camera_effects_service::EffectsFlow,
    /// Processeur d'effets : prêt, ou en préparation (message « Préparation
    /// des effets… » comme Tauri).
    camera_effects_ready: bool,
    camera_effects_status_error: Option<String>,
    /// Dernier échec d'application d'un réglage (retour arrière affiché).
    camera_effects_apply_error: Option<String>,
    camera_background_requests: crate::camera_import::Requests,
    /// Une seule sonde d'état à la fois, arrêtée avec la modale.
    camera_effects_polling: bool,
    /// Une seule tâche de conversion d'aperçu à la fois.
    camera_pump_running: bool,
    /// Identité de la modale courante : une conversion lancée avant une
    /// fermeture/réouverture ne peint pas sa frame dans la nouvelle.
    camera_modal_token: u64,
    /// Compteurs de la fixture (preuve de clic, jamais lus en production).
    #[cfg(debug_assertions)]
    preview_camera_counts: [u32; 3],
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
                            // Fil ouvert : son brouillon, le salon garde le sien.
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
                // Inscription : les règles se cochent au fil de la frappe.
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
                // Retour sur Sion : les invitations en attente se signalent.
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
        // Windows ne prévient pas une fenêtre qu'il masque sur un autre bureau
        // virtuel : la question est reposée toutes les 2 s, et seulement
        // quand un fond animé existe.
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
                        // Un lien d'invitation attend peut-être la session
                        // que cet événement vient de rendre prête.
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
            #[cfg(feature = "native-voice")]
            meeting: meeting::MeetingState::default(),
            #[cfg(feature = "native-voice")]
            meeting_gesture: None,
            #[cfg(feature = "native-voice")]
            meeting_focus: cx.focus_handle(),
            #[cfg(feature = "native-voice")]
            suspended_streams: HashSet::new(),
            #[cfg(feature = "native-voice")]
            video_view_sent: RefCell::new(None),
            #[cfg(all(debug_assertions, feature = "native-voice"))]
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
            #[cfg(feature = "native-voice")]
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
                let entite = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(t("spaces.searchRoomsPlaceholder"))
                });
                entite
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
            #[cfg(feature = "native-voice")]
            voice: Default::default(),
            #[cfg(feature = "native-voice")]
            videos: HashMap::new(),
            #[cfg(feature = "native-voice")]
            camera_modal: None,
            #[cfg(feature = "native-voice")]
            camera_image: None,
            #[cfg(feature = "native-voice")]
            camera_devices: Vec::new(),
            #[cfg(feature = "native-voice")]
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
            #[cfg(feature = "native-voice")]
            popouts: HashMap::new(),
            #[cfg(feature = "native-voice")]
            audio_devices: Value::Null,
        };
        app.focus.focus(window, cx);
        if let Some(message) = crate::tauri_import::take_pending_banner(&backend.directory) {
            app.notice = Some((message, Instant::now()));
        }
        backend.dispatch(Action::Restore);
        app.refresh_language(window, cx);
        Self::start_update_checks(cx);
        app
    }

    fn receive(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if self.receive_update(&event, cx) {
            return;
        }
        if let Event::Activate { link } = event {
            self.receive_activate(link, window, cx);
            return;
        }
        if self.login_event(&event, window, cx) {
            return;
        }
        // Volet Voix : ses requêtes (catalogue, génération, publication) sont
        // routées avant toute logique d'overlay. Une génération n'ouvre aucun
        // overlay ; sans ce routage sa réponse retomberait dans `Completed`.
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
        // Compte-rendu local : ses réponses sont corrélées par l'id réservé au
        // clic. Interceptées ici, avant tout routage générique, elles ne
        // peuvent ni écrire dans `self.error` ni remplir l'overlay courant.
        if self.transcript_summary_event(&event, cx) {
            cx.notify();
            return;
        }
        // Copie d'image : réponse corrélée par requête, consommée avant le
        // filtre d'aperçu (le mode fixture doit voir la confirmation).
        if self.image_copied_event(&event, cx) {
            cx.notify();
            return;
        }
        // Assistant d'accueil : clé de récupération et nom affiché.
        if self.onboarding_event(&event, cx) {
            return;
        }
        // Alias d'un lien d'invitation résolu par le serveur.
        if self.link_target_event(&event, window, cx) {
            return;
        }
        // Annuaire et champ « Rejoindre » (Découvrir, assistant d'accueil).
        if self.directory_event(&event, cx) {
            return;
        }
        // Entrée dans un Espace : salons communs rejoints d'office.
        if self.space_entry_event(&event, cx) {
            return;
        }
        // Réponse de la hiérarchie d'espace demandée par « Choisir des salons ».
        if let (Some((attendu, espace)), Event::Completed { id, data }) =
            (self.space_request.clone(), &event)
        {
            if *id == attendu {
                self.space_request = None;
                self.space_pending = false;
                self.space_rooms = Some((espace, data.clone()));
                cx.notify();
                return;
            }
        }
        // Adhésion groupée de « Choisir des salons » : le moteur a rejoint les
        // salons un par un et rend les échecs avec leur message. Les échecs
        // restent sélectionnés, la liste est relue pour « Déjà rejoint ».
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
                        // Relit la hiérarchie : les salons rejoints prennent
                        // leur badge, les échecs restent proposés.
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
        // Réponse attendue par la fenêtre « Gérer l'Espace ».
        if self.space_event(&event) {
            cx.notify();
            return;
        }
        // Réponse attendue par « Ajouter un Espace » (options ou mutation).
        if self.add_space_event(&event, window, cx) {
            cx.notify();
            return;
        }
        // Réponse attendue par les paramètres d'un salon, ou par le nettoyage
        // des conversations privées vides.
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
            // Compte validé : l'invitation qu'il a utilisée n'est plus
            // proposée (celle de l'espace proposé, s'il a été coché).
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
        // Extrait de référence du volet Voix : ses retours passent avant le
        // filtre des lecteurs locaux et avant le routage générique, y compris
        // un `PlayerFailed` tardif d'un lecteur déjà arrêté.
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
            // Fenêtre du lecteur sur un fichier local : seul un lecteur déjà
            // ouvert (ou son échec) revient, jamais une réponse réseau.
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
                    // Événement Sion synthétique du harnais Transcription :
                    // même routage que le flux Matrix (segments, sessions).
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
            // Traité par `admin_event` avant ce filtre (icône choisie dans le
            // formulaire de création de salon).
            Event::AdminRoomAvatar { .. } => {}
            Event::ChatVideo { id, result } => self.chat_video_result(id, result, window, cx),
            // Traités par receive_update et receive_activate avant ce match.
            Event::UpdateChecked { .. }
            | Event::UpdateProgress { .. }
            | Event::UpdateInstalled(_)
            | Event::Activate { .. } => {}
            // Routés par `login_event` en tête de `receive`.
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
                    // L'aperçu de l'assistant montre la bannière posée.
                    if let Some(onboarding) = &mut self.onboarding {
                        onboarding.banner = banner.clone();
                    }
                    if let Some(overlay) = &mut self.overlay {
                        if matches!(overlay.kind, OverlayKind::Page(Page::Profile)) {
                            overlay.data["banner"] = json!(banner);
                        }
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
                    // Le fichier choisi n'est pas une image lisible : la
                    // surface ouvrante porte le message, comme avant.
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
                    // Le profil d'un autre compte est arrivé : les brouillons
                    // Voix de l'ancien compte ne doivent pas suivre.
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
                    if let Some(image) = image {
                        if let Some(old) = self.background_frames.insert(key.clone(), image) {
                            let _ = window.drop_image(old);
                        }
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
                        // Décompte à la seconde (Tauri `setInterval`) et sonde
                        // des appareils toutes les 3 s : le premier appareil
                        // inconnu est le téléphone qui vient de scanner.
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
                                if ticks % 3 == 0 {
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
                // Profil vierge : `reprendre()` a répondu sans session, et le
                // `Deconnecte` du watch ne se distingue pas de celui du
                // démarrage. Sans cet événement, `restoring` restait vrai et
                // le bouton affichait « Connexion en cours… » indéfiniment.
                self.restoring = reprise_terminee(self.restoring, resumed);
                if !resumed {
                    self.saved_session = false;
                }
                self.open_deferred_invitation(window, cx);
            }
            Event::Connection(state) => {
                // Une reprise de session garde `restoring` vrai pendant
                // « Connexion » : c'est elle qui affiche le bandeau de
                // reconnexion. Le Deconnecte initial du watch (avant l'appel
                // à `Action::Restore`) ne doit pas l'éteindre : c'est
                // `Event::RestoreFinished` qui rend le formulaire.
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
                    // Une restauration qui aboutit à « Connexion » a trouvé
                    // une session enregistrée, même si le serveur manque.
                    self.session_ouverte = true;
                }
                if matches!(state, EtatConnexion::Connexion) && login_avant {
                    // Connexion demandée depuis le formulaire : la session
                    // enregistrée (si elle existait) vient d'être effacée.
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
                    // Un compte peut attendre la validation d'un admin : la
                    // connexion lit son état avant d'ouvrir l'assistant.
                    let onboarding = self.pending_onboarding.take();
                    self.login_connected(onboarding, window, cx);
                    self.connected_at = chrono::Utc::now().timestamp_millis();
                    self.backend.dispatch(Action::LoadProfile);
                    self.password
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    // Retour du réseau : les médias et aperçus en échec sont
                    // oubliés, et chaque message en erreur repart une seule
                    // fois. Un nouvel échec attend la transition suivante,
                    // donc pas de boucle de renvoi.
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
                    // L'identité du compte quitté ne doit pas survivre à une
                    // déconnexion explicite.
                    self.compte = None;
                    // Un ajout en cours ne survit pas à un changement de
                    // compte : job annulé, copie stagée et clip supprimés.
                    self.cleanup_import_temps();
                    self.camera_background_requests.cancel();
                    // Brouillons et génération Voix appartiennent au compte
                    // précédent : rien ne les suit vers le suivant.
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
                    // Les transcriptions du compte précédent ne doivent ni
                    // s'afficher ni répondre à une demande rouverte après la
                    // reconnexion.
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
                    // Jeton refusé à la reprise : les réglages attendent la
                    // reconnexion, un autre compte les videra.
                    if session_avant && !reprise_avant {
                        self.forget_account_preferences(window, cx);
                    }
                }
                if let EtatConnexion::Erreur { message } = &state {
                    // Une session existe : le bandeau porte l'erreur, pas le
                    // toast global (sinon il se répète à chaque synchro).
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
                // Avant `accept_knock_invites`, qui vide `knocked`.
                self.announce_space_invitations(cx);
                // Une invitation qui répond à ma demande d'accès s'accepte
                // d'office (les Espaces attendraient sinon un clic).
                self.accept_knock_invites();
                // Reprise des suppressions persistées : une file interrompue
                // repart à la première liste de salons du compte connecté.
                self.transcript_delete_resume_all(cx);
                // Une invitation de transcription peut arriver pendant
                // l'appel : GPUI applique la règle 3.4 quand la liste change.
                #[cfg(feature = "native-voice")]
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
                // La synchro qui suit une mutation d'état est le moment où
                // la fenêtre peut confirmer la valeur envoyée : on relit
                // alors l'aperçu (borné à une fois toutes les deux secondes).
                self.room_sync_refresh(window, cx);
                // L'Accueil vient de perdre son dernier salon : on passe au
                // premier Espace plutôt que d'afficher une liste vide.
                if self.leave_empty_home(None) {
                    self.persist();
                }
                // Un fantôme dont la déclaration a expiré ou changé n'a plus
                // besoin de son témoin local.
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
                    } else {
                        if let Some(room) = self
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
            }
            Event::Timeline(timeline) => {
                self.admin_notice(&timeline, window, cx);
                // Son ou mème ajouté, modifié ou supprimé ailleurs (autre
                // membre, autre appareil) : la board se relit, même panneau
                // fermé. Sinon une carte supprimée restait dans la liste, et
                // un clic la lançait encore pour tout l'appel.
                if !self.preview_mode
                    && self.board_room.as_deref() == Some(timeline.salon.as_str())
                {
                    self.schedule_board_reload(cx);
                }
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
                {
                    // Son de message : même exclusion que l'alerte — rien dans
                    // le salon d'administration, rien pour le robot ni dans une
                    // salle où il répond (`sonnerNouveaux`, `isAdminRoom`).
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
                // Avant que le repère du salon n'avance : un fil vu pour la
                // première fois part du repère actuel du salon.
                self.init_thread_markers(&salon);
                if active {
                    self.fill_history(&salon);
                    // Le repère suit la vue : ce qui arrive dans le salon
                    // ouvert n'est jamais compté comme non lu.
                    self.mark_room_read(&salon);
                    // Message d'un autre alors qu'on lit l'historique plus
                    // haut : la flèche « aller tout en bas » porte le point
                    // rouge de Tauri (`nonLusEnDessous`). La vue, elle, ne
                    // bouge pas (l'ancre ci-dessous la replace).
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
                        #[cfg(feature = "native-voice")]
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
                #[cfg(feature = "native-voice")]
                if event.type_ == "com.sion.voice_kick"
                    && self.voice.room.as_ref() == Some(&event.salon)
                {
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::ModerationEvent(event.clone()));
                }
                if event.type_ == sion_matrix::TYPE_SUPPRIME {
                    // Tombstone : quitter, oublier et retirer la session de
                    // l'historique, en direct comme à la synchro.
                    self.transcript_session_deleted(&event, cx);
                } else if event.type_ == crate::transcription::V2_MARKER_EVENT_TYPE {
                    // Projection v2 -> marqueur v1 pour la bannière et
                    // l'historique d'affichage. Le lien est la source
                    // autoritaire ; le start v2 seul ne montre rien.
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
            Event::TranscriptHistory {
                request,
                room,
                result,
            } => {
                // Seule la réponse de la demande en vol (même id, même salon)
                // est acceptée : un autre salon, un ancien essai ou une
                // réponse d'avant déconnexion ne lève pas le chargement
                // courant et ne repeuple pas le cache.
                let Some(result) = self.transcript_history.resolve(request, &room, result) else {
                    return;
                };
                if let Ok(events) = result {
                    // Les marqueurs v2 deviennent la projection v1 que la
                    // bannière et l'historique savent lire (comme en direct).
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
                    // Fusion, pas remplacement : des segments live peuvent être
                    // arrivés après la requête (et un id ne doit exister qu'une
                    // fois).
                    let merged = transcripts::merge_history(
                        self.transcripts.remove(&room).unwrap_or_default(),
                        events,
                    );
                    self.transcripts.insert(room, merged);
                }
                // En échec, le cache reste intact ; l'état d'erreur local est
                // déjà posé par `resolve` et le bouton Réessayer relance une
                // demande neuve.
            }
            Event::TranscriptSummaryPublished {
                request,
                room,
                session,
                result,
            } => {
                // Succès : un événement local rejoint le cache du salon de
                // session pour que la lecture n'attende pas l'écho. Échec : le
                // résultat local reste, l'erreur propose « Réessayer ».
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
                // Une demande qui démarre déplie la bannière (hors du panneau
                // Compte), comme VerificationBanner.tsx.
                if active && !was_active {
                    self.verification_expanded = true;
                    self.verification_dismissed = false;
                }
                // Le téléphone connecté demande sa vérification : la modale QR
                // laisse place à la bannière.
                if active && (self.login_qr.is_some() || self.login_qr_connected.is_some()) {
                    self.close_login_qr(window);
                    // Comme Tauri : `toggleAccountPanel()` referme le panneau
                    // pour laisser voir la bannière.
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
                // Droits ou galerie relus : le formulaire ne survit pas à une
                // perte d'écriture ni à un changement de board.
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
                    // Échec : l'entrée part (plus jamais « None = définitif »),
                    // et la garde `ready` empêche toute nouvelle demande avant
                    // le cooldown court d'un aperçu.
                    self.link_previews.remove(&url);
                    self.link_preview_failed.note(&url);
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
                        .input.set_value(path.clone(), window, cx);
                }
                if tool == "yt-dlp" {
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
                // Une demande d'accès n'ouvre rien (on n'est pas encore
                // entré) ; un Espace rejoint se choisit dans le rail.
                let knocked = data["knocked"] == true;
                let joined_space = data["space"] == true && !knocked;
                let created_room = data
                    .get("room")
                    .and_then(Value::as_str)
                    .filter(|_| !knocked && !joined_space)
                    .map(str::to_owned);
                if joined_space {
                    if let Some(space) = data["room"].as_str() {
                        self.preferences.active_space = Some(space.into());
                        self.persist();
                    }
                }
                if knocked {
                    if let Some(room) = data["room"].as_str() {
                        self.remember_knock(room);
                    }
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
                // « Débloquer » ne rend rien : la liste est relue, sinon la
                // personne débloquée restait affichée jusqu'à « Rafraîchir ».
                let completed_unignore = data.is_null()
                    && self.overlay.as_ref().is_some_and(|overlay| {
                        overlay.request == Some(id)
                            && matches!(overlay.kind, OverlayKind::Page(Page::Ignored))
                    });
                if let Some(overlay) = &mut self.overlay {
                    if overlay.request == Some(id) {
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
                            // La préparation garde le brouillon (source,
                            // plages) et n'écrase pas les métadonnées.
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
                    // Tauri recharge explicitement `loadSessions()` après
                    // `deleteDevice` : sans cela la ligne supprimée resterait.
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
                // Nouveau mot de passe refusé : la règle en cause, en clair.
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
                // Un profil importé ne transporte pas les profils de
                // navigateur : ceux de cet appareil restent.
                preferences.video_sites = std::mem::take(&mut self.preferences.video_sites);
                self.preferences = preferences;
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
                // Installation, sélection ou suppression : invalider même
                // quand le preset ne change pas, sinon un modèle supprimé
                // laisserait le bouton disponible sur un cache périmé.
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
                // Un résultat d'une demande remplacée, d'une modale fermée ou
                // d'une ancienne session ne touche à rien.
                if !self.camera_background_requests.accept(request) {
                    return;
                }
                match result {
                    Ok(imported) => {
                        if let Some(modal) = self.camera_modal.as_mut() {
                            modal.local_error = None;
                        }
                        // Même chemin versionné que le panneau : le fond importé
                        // est appliqué et nommé en une seule version. Rien n'est
                        // persisté avant l'ACK du moteur.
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
            // Toujours consommé en amont par `image_copied_event`.
            Event::ImageCopied { .. } => {}
            Event::MediaFailed { request, message } => {
                if self.inline_failed(request,message.clone()) { cx.notify();return }
                if self.opening_media != Some(request) {
                    return;
                }
                self.opening_media = None;
                // Une galerie dont l'image échoue ne doit pas rester bloquée
                // sur un voile sans contenu ni contrôle utile.
                if self.image_gallery.is_some() {
                    self.image_gallery = None;
                    // Aperçu détaché : rendre la surface d'origine au lieu de
                    // laisser le fil sans la visionneuse qui l'avait ouvert.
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
                if image.is_none() {
                    // Échec : l'URL quitte les demandes en vol et n'est
                    // redemandée qu'après le cooldown (ou à la reconnexion),
                    // au lieu de rester bloquée jusqu'au redémarrage.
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

    /// Identité Matrix courante : celle de `Connecte`, sinon la dernière
    /// connue — une coupure ou une reconnexion ne doit pas effacer l'espace.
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

    /// Ce qu'il faut savoir d'un message pour décider de l'annoncer : Tauri
    /// n'alerte ni dans le salon d'administration, ni dans une salle où répond
    /// le robot, ni pour un message du robot
    /// (`useMatrixStore` : `botDansLaSalle || roomId === findAdminRoom()`,
    /// puis `isAdminBot`).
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

    /// Le robot d'administration répond-il dans ce salon ? Tauri lit
    /// `getJoinedMembers()` ; ici, les détails chargés du salon et son fil
    /// suffisent, et reconnaissent la salle de commandes comme le MP du robot
    /// avant même de l'avoir ouvert.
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
        // Fils : une réponse dans un fil suivi notifie comme une réponse ; la
        // citation de repli d'un fil non suivi n'en est pas une.
        let reply = match &message.thread {
            Some(thread) => {
                let reads = self.thread_reads(&timeline.salon);
                threads::thread_activity(&timeline.messages, &thread.root_id, &reads).followed
                    || (!thread.falling_back && reply_to_me)
            }
            None => reply_to_me,
        };
        #[cfg(feature = "native-voice")]
        let voice = self.voice.room.as_ref() == Some(&timeline.salon);
        #[cfg(not(feature = "native-voice"))]
        let voice = false;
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
    /// Vrai seulement quand une modale recouvre réellement le chat.
    ///
    /// À utiliser partout où l'on désactive un geste du chat ou du composeur :
    /// les panneaux latéraux Paramètres et Compte laissent le chat utilisable
    /// chez Tauri, alors qu'une `Form` ou une page modale non.
    #[cfg(feature = "native-voice")]
    fn blocking_overlay(&self) -> bool {
        if self.camera_modal.is_some() {
            return true;
        }
        // Pendant un décodage intra-galerie, `overlay` est None mais le voile
        // de la visionneuse possède déjà la fenêtre : composeur, collage et
        // glisser doivent rester bloqués.
        if self.image_gallery.is_some() {
            return true;
        }
        self.overlay
            .as_ref()
            .is_some_and(|overlay| overlay.kind.blocks_chat())
    }

    #[cfg(not(feature = "native-voice"))]
    fn blocking_overlay(&self) -> bool {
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

    /// Une session s'ouvre pour `user` : les réglages d'un autre compte sont
    /// vidés. Le salon et le vocal « au démarrage » ne valent que pour une
    /// session reprise (`connue`), pas pour qui vient de se connecter.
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
            .dispatch(Action::Shortcuts(self.preferences.clone()));
        self.sync_voice_settings();
        self.persist();
    }
    fn refresh_list(&mut self) {
        self.chat_rows = self.chat_groups(self.active_messages());
        #[cfg(debug_assertions)]
        self.trace_chat_rows();
        self.list.reset(self.chat_rows.len() + self.active_pending_rows().count());
    }

    /// Remonte l'historique du salon ouvert tant que son fil est trop court
    /// pour défiler (voir `wants_history`) : à chaque fil reçu et après
    /// chaque page chargée, jusqu'à remplir la vue ou atteindre le début.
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

    /// Messages en attente qui ont leur propre ligne en bas du fil : les
    /// nouveaux messages du salon ouvert. Une modification en attente
    /// s'affiche sur le message qu'elle modifie.
    fn active_pending_rows(&self) -> impl Iterator<Item = &PendingMessage> {
        let room = self.preferences.active_room.as_deref();
        // Fils à part : un envoi dans un fil s'affiche dans son fil.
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
            // Revenir dans un salon redonne sa chance à l'historique.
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
        // Le texte en cours reste là où il a été écrit (salon ou fil) ; un
        // fil ouvert se referme, le nouveau salon s'ouvre sur ses messages.
        self.stash_composer(cx);
        self.thread_panel.open = None;
        self.thread_panel.room_seen = None;
        self.thread_panel.menu = false;
        self.emoji_picker = None;
        // Un menu de message ancré sur une autre conversation ne survit pas au
        // changement de salon : sa cible a disparu de l'écran.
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
        // Salon neuf : la vue repart collée au bas, la flèche n'a rien à
        // signaler et le point rouge du salon précédent ne la suit pas.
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
            // Le board a changé : le formulaire Voix de l'ancien board est
            // fermé et sa génération annulée avant toute nouvelle requête.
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

    /// Relit la board affichée 400 ms plus tard : une rafale de changements
    /// (plusieurs ajouts, une suppression et sa rédaction) ne coûte qu'une
    /// lecture.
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

    /// Ouvre Paramètres → Audio et amène la carte transcription dans la vue.
    /// Le défilement est calculé après la frame qui vient de mesurer la page :
    /// les bornes de la carte et celles de la zone défilante « settings »
    /// sont alors à jour, sans dépendre d'un offset codé en dur.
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
        // Les contrôles privés n'ont pas de session : le vote et la clôture
        // sont journalisés puis court-circuités, comme les envois de formulaire.
        #[cfg(debug_assertions)]
        if self.preview_mode {
            if let UiAction::Mutate(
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
                    // L'aperçu n'a pas de sélecteur de fichiers : l'éditeur
                    // 3:1 s'ouvre sur une image déterministe (harnais).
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
                    // Occupé pendant le sélecteur (pas de second sélecteur),
                    // puis pendant le téléversement après recadrage.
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
            #[cfg(all(debug_assertions, feature = "native-voice"))]
            UiAction::Popout(key) => {
                self.backend.voice.net.lock_or_recover().insert(key.clone());
                let frame = self.stream_frame(&key);
                let suspended = self.stream_suspended(&key);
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
                    // Aperçu : le payload complet (serveurs `via` compris)
                    // est écrit pour le harnais, puis la fenêtre se ferme
                    // comme après une adhésion réussie.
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
                if self.preview_mode {
                    if let Ok(mut file) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(self.backend.directory.join("preview-room-actions.jsonl"))
                    {
                        use std::io::Write as _;
                        let _ =
                            writeln!(file, "{}", json!({ "action": "mark-read", "room": room }));
                    }
                }
                cx.notify();
            }
            UiAction::RoomCopyLink(link) => {
                cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    // Relecture par la même plateforme : le vérificateur voit
                    // que l'écriture a bien atteint le presse-papiers, pas
                    // seulement que l'action a été construite.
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
            #[cfg(feature = "native-voice")]
            UiAction::ShareFloat => {
                self.preferences.layout.share_floating = true;
                self.persist();
                cx.notify();
            }
            #[cfg(feature = "native-voice")]
            UiAction::ShareStep(pas) => {
                // Mêmes partages que les onglets : ceux en fenêtre n'y sont pas.
                let total = self.share_keys().len();
                if total > 0 {
                    let courant = self.share_index.min(total - 1) as i32;
                    self.share_index = ((courant + pas).rem_euclid(total as i32)) as usize;
                    self.sync_video_view();
                    cx.notify();
                }
            }
            #[cfg(feature = "native-voice")]
            UiAction::SetShareMute(key, muted) => self.set_share_mute(&key, muted, cx),
            #[cfg(feature = "native-voice")]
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
            #[cfg(feature = "native-voice")]
            UiAction::HideShare(key) => {
                // Masquer coupe vraiment le flux (le SFU cesse de l'envoyer),
                // pas seulement l'affichage.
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
            #[cfg(feature = "native-voice")]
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
                // Plein écran du système, pas seulement de la fenêtre : le
                // partage occupe l'écran entier, barre des tâches comprise.
                window.toggle_fullscreen();
                self.sync_video_view();
                cx.notify();
            }
            #[cfg(feature = "native-voice")]
            UiAction::Pip(key) => self.act(UiAction::PipMany(vec![key]), window, cx),
            #[cfg(feature = "native-voice")]
            UiAction::PipMany(keys) => {
                let focus = popout::default_focus(keys.iter());
                self.act(UiAction::PipManyFocus { keys, focus }, window, cx);
            }
            #[cfg(feature = "native-voice")]
            UiAction::PipManyFocus { keys, focus } => {
                // Détacher une caméra agrandie referme l'agrandissement :
                // `CameraStrip.tsx` fait `setSelected(null)` dans `detach`
                // comme dans `detachSystem`, sinon la même caméra resterait
                // peinte en grand derrière le PiP.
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
                // Une fenêtre existe déjà pour un des flux : c'est la même
                // fenêtre qui est resynchronisée (tuiles, focus, routage par
                // clé). Un flux ajouté n'est jamais abandonné au profit d'un
                // simple « premier plan ».
                if let Some(handle) = keys.iter().find_map(|key| self.pips.get(key)).copied() {
                    if handle
                        .update(cx, |view, window, cx| {
                            view.sync_tiles(tiles.clone(), focus.clone(), window, cx);
                            window.activate_window();
                        })
                        .is_ok()
                    {
                        for key in &keys {
                            if let Some(other) = self.pips.get(key).copied() {
                                if other != handle {
                                    let key = key.clone();
                                    let _ = other.update(cx, |view, window, cx| {
                                        if view.remove(&key, window, cx) {
                                            window.remove_window();
                                        }
                                    });
                                }
                            }
                            self.pips.insert(key.clone(), handle);
                        }
                        self.sync_video_view();
                        cx.notify();
                        return;
                    }
                }
                // Petite fenêtre au-dessus du reste : `WindowKind::PopUp` est
                // le seul type que cette GPUI place au premier plan. Une
                // seule tuile reprend la taille du PiP Tauri (480×270) ;
                // plusieurs gardent les formats côte à côte / 2×2.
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
                // Position restaurée puis aimantée à un coin (seuil 48 px).
                // Sous Wayland, le compositeur peut l'ignorer : sans recours.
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
                // Le PiP lit le son dans les préférences et publie le pointeur
                // par le moteur voix, sans que `popout` en dépende.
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
                // Son initial du flux focalisé : un rendu ne peut pas lire
                // l'application (la fenêtre s'ouvre pendant son emprunt).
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
                        // Une même fenêtre pour chaque partage de la grille :
                        // les images de chacun y sont routées par clé.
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
            // Un Espace en invitation n'a rien à montrer avant d'être rejoint :
            // sa carte d'invitation, sans quitter l'Espace en cours (Tauri
            // ouvrait de même « gérer » sur l'invitation).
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
                        #[cfg(feature = "native-voice")]
                        self.sync_video_view();
                    }
                    "share-cursor" => {
                        let enabled = value == "on";
                        self.preferences.layout.share_cursor = enabled;
                        self.persist();
                        // Garde de publication et expire ciblé au passage OFF,
                        // synchrones pour qu'un mouvement immédiat ne parte pas.
                        self.backend.voice.set_share_cursor(enabled);
                    }
                    "share-mute" => {
                        self.preferences.share_muted = value == "on";
                        self.persist();
                        // Applique tout de suite : le mélangeur reprend le
                        // nouveau gain sur chaque piste de partage.
                        self.backend.voice.dispatch(
                            crate::voice::VoiceCommand::ParticipantVolumes(
                                self.preferences.clone(),
                            ),
                        );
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
                        // Le layout par défaut réactive « souris partagée » :
                        // la garde du moteur doit suivre la préférence.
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
                        // Ce qui a été lu dans le salon l'a été dans ses fils.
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
                    // La croix du module détenait le focus : il retourne à
                    // l'ouvreur, ou à l'application si rien n'était focalisé
                    // (`PanneauLateral.tsx:46-50`).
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
                    // Le focus va à la croix du module ouvert dès maintenant :
                    // attendre son rendu laissait la croix du module précédent
                    // focalisée quand deux modules s'enchaînaient.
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
                    // Fermer le module abandonne la génération en vol, mais
                    // garde les compte-rendus déjà obtenus : les rouvrir ne
                    // relance jamais le modèle.
                    self.transcript_summary_panel_closed();
                }
                if panel == "soundboard" || panel == "memeboard" {
                    self.update_board();
                    // Module refermé : plus aucune surface pour le formulaire
                    // Voix, il est fermé (une génération en vol est annulée).
                    let soundboard_open = self
                        .preferences
                        .panels
                        .iter()
                        .any(|ouvert| ouvert == "soundboard");
                    if panel == "soundboard" && !soundboard_open {
                        let fermeture = self.voice_panel.fermer();
                        self.voice_panel_fermeture(fermeture);
                        self.voice_panel_purger_sondes();
                        cx.notify();
                    } else {
                        let fermeture = self.voice_panel_invalider(self.board_can_upload);
                        self.voice_panel_fermeture(fermeture);
                        cx.notify();
                    }
                }
                if let Some(room) = &self.preferences.active_room {
                    if panel == "pins" {
                        if !self.preview_mode {
                            self.backend.dispatch(Action::Pins(room.clone()));
                        }
                    }
                    if panel == "transcription" {
                        // Le module suit le vocal *connecté*, pas le salon
                        // texte actif : un salon différent ne doit jamais
                        // fournir le corpus de la réunion. Une demande déjà en
                        // vol pour ce salon n'est pas doublée.
                        if let Some(voice_room) = self.transcript_voice_room() {
                            if !self.preview_mode {
                                self.request_transcript_history(voice_room);
                            }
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
                // La liste du canal par défaut appartient à l'onglet Général :
                // changer de page la referme, sans laisser un panneau orphelin.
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
                // Le popover du menu ⋯ garde le focus après son choix : la
                // fenêtre le reprend pour qu'Échap et les raccourcis vivent.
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
                    // L'éditeur de recadrage passe devant tout : Échap le
                    // referme avant la surface qui l'a ouvert.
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
                // L'assistant d'accueil ne se ferme que par « Terminer » :
                // Échap ne doit pas non plus donner le focus au composeur
                // caché derrière lui.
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
                    // Le champ de recherche du dialogue peut détenir le focus :
                    // détruit avec lui, il laisse la fenêtre sans focus et
                    // Échap ne ferme plus la surface suivante.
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
                // Fil ouvert, sans modale ni réponse en cours : Échap
                // revient au salon.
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
                // Fermer la modale coupe la préécoute du découpeur : aucune
                // lecture ne survit à la surface qui l'a lancée.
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
                // Le mot de passe est gardé le temps de la fenêtre : un nouveau
                // code ne le redemande pas (ConnexionTelephoneModal.tsx).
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
                // Inscription : le bouton principal mène l'étape en cours.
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
                // Une réponse à un message de fil part dans ce fil (le moteur
                // la route) : le fil est noté pour la vue du fil et le mode
                // « Fils à part ». Fil ouvert : tout envoi y part.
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
                    // Dans un fil, le salon n'a pas été lu : son repère reste.
                    Some(root) => {
                        self.thread_panel.drafts.remove(root);
                    }
                    None => {
                        self.preferences.drafts.remove(&room);
                        // Écrire vaut lecture, comme `markAsRead` de
                        // `MessageList.tsx` (le dernier message, expéditeur
                        // compris, hors envois en cours). Sans cet appel, le
                        // repère n'avançait qu'à l'écho du fil : un changement
                        // de salon dans l'intervalle le laissait en arrière et
                        // rouvrait des non-lus déjà lus.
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
                // L'erreur disparaît avant le dispatch : un second clic pendant
                // le vol ne peut pas relancer une deuxième requête.
                let Some(action) = retry_action(pending) else {
                    return;
                };
                pending.error = None;
                self.backend.dispatch(action);
                cx.notify();
            }
            UiAction::Reply(event) if self.open_thread_root() == Some(event.as_str()) => {
                // Dans le fil ouvert, répondre au départ, c'est écrire au fil.
                self.reply = None;
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            UiAction::Reply(event) if self.threads_separate() && self.open_thread_root().is_none() => {
                // Fils à part : « Répondre » ouvre le fil du message, ou en
                // lance un sur un message ordinaire.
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
                // Même geste que `MessageList.tsx` : on lâche l'ancre du
                // bandeau des non-lus, on recolle au bas, on marque lu, et la
                // flèche disparaît (l'état « en bas » est relu au rendu).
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
                // Message du fil ouvert : on y défile, le salon reste caché.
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
                        // Hors du fil ouvert : retour au salon, au message.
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
                        // Réponse de fil retirée du salon (Fils à part) : on
                        // ouvre son fil.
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
                    // Frontière locale du bouton Copier du module : le texte
                    // envoyé au presse-papiers est exactement le corpus affiché.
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
                if let Some(video) = &mut self.chat_video {
                    if video.request.is_none() {
                        video.height = Some(height);
                    }
                }
            }
            // Choisir un navigateur relance avec lui, sauf s'il a plusieurs
            // profils : leur liste s'affiche, et une ligne relance.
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
                // Le bouton « @ » insère le marqueur puis ouvre la liste, comme
                // le client Tauri (`inserer("@")` passe par `handleChange`).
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
                // Première clé libre : aucune réponse n'est jamais supprimée
                // au milieu, donc l'ordre du formulaire reste celui du tableau.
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
                // Le texte d'invite suit le rang de la réponse, comme
                // `Option ${i + 1}` dans la référence.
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
                // La référence garde toujours au moins deux réponses.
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
                // Tauri : passer en qualité personnalisée déplie « Réglages
                // avancés » dans la fenêtre d'options.
                if key == "share-auto-quality"
                    && self.preferences.share_quality_mode == "custom"
                    && self.share_options.is_some()
                {
                    if let Some(options) = &mut self.share_options {
                        options.advanced_open = true;
                    }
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
                // Tauri demande confirmation avant de fermer la session.
                self.open_form(FormKind::LogoutConfirm, String::new(), window, cx);
            }
            UiAction::Avatar => {
                if self.avatar_uploading {
                    return;
                }
                self.account_notice = None;
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    // L'aperçu n'a pas de sélecteur de fichiers : l'éditeur
                    // s'ouvre sur une image déterministe (harnais).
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
                    // Une seule logique d'effets, y compris depuis les
                    // Paramètres : versionnée, succès seul persisté.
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
                // Quitter l'onglet Voix referme le formulaire inline : sa
                // surface n'est plus peinte. Une génération en vol est annulée.
                if !voices {
                    let fermeture = self.voice_panel.fermer();
                    self.voice_panel_fermeture(fermeture);
                    // Le formulaire n'est plus peint : ses sondes ne doivent
                    // pas rester dans la trace d'une frame précédente.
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
            UiAction::Save(url, name) => {
                // Aucun enregistrement tant que l'image courante n'est pas
                // peinte (le bouton est absent, ceci couvre un chemin direct).
                if self.image_gallery.is_some()
                    && !self
                        .overlay
                        .as_ref()
                        .is_some_and(|o| matches!(o.kind, OverlayKind::Image { .. }))
                {
                    return;
                }
                // Aperçu : on consigne aussi la cible réellement visée, que
                // le harnais compare à l'image affichée.
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    let _ = std::fs::write(
                        self.backend.directory.join("preview-save.json"),
                        json!({"url": url, "name": name}).to_string(),
                    );
                }
                // Rangé sans question dans le dossier des téléchargements ;
                // la ligne apparaît dans le centre (downloads.rs).
                let dir = self.download_dir();
                self.start_download(url, name, downloads::DownloadTarget::Folder(dir), cx);
            }
            UiAction::CopyImage(url) => {
                // Même garde que `Save` : rien tant que l'image de la galerie
                // n'est pas peinte (le bouton est alors absent).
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
                // Aperçu : consigner la cible réellement visée ; l'action
                // réelle part quand même, seul le presse-papiers du poste en
                // est l'effet.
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
                if matches!(command, "asr-select" | "asr-model") {
                    if let Some(preset) = fields["model"].as_str() {
                        if self.preferences.transcription_preset != preset {
                            self.preferences.transcription_model = None;
                        }
                        self.preferences.transcription_preset = preset.into();
                        self.transcription_ready.borrow_mut().take();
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
                // Harnais DÉMO du volet Voix : compte la préécoute réelle du
                // résultat (le chemin de lecture reste `open_file` ci-dessous).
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
                // Tauri : le bouton partage ouvre la fenêtre d'options quand
                // rien n'est publié ; pendant le partage il l'arrête, et
                // pendant un démarrage il l'annule (comportement conservé).
                if self.voice.sharing || self.voice.share_starting {
                    #[cfg(feature = "native-voice")]
                    self.backend
                        .voice
                        .dispatch(crate::voice::VoiceCommand::Share);
                } else {
                    self.open_share_options(false);
                }
            }
            #[cfg(feature = "native-voice")]
            UiAction::MeetingShow(focus) => self.meeting_open_internal(focus, window, cx),
            #[cfg(feature = "native-voice")]
            UiAction::MeetingSystem => self.meeting_open_system(window, cx),
            #[cfg(feature = "native-voice")]
            UiAction::MeetingInternal => self.meeting_open_internal(None, window, cx),
            #[cfg(feature = "native-voice")]
            UiAction::MeetingClose => self.meeting_close(window, cx),
            #[cfg(feature = "native-voice")]
            UiAction::MeetingToggleMode => {
                if self.meeting.mode == meeting::MeetingMode::Closed {
                    self.meeting_open_internal(None, window, cx);
                } else {
                    self.meeting_close(window, cx);
                }
            }
            #[cfg(feature = "native-voice")]
            UiAction::MeetingToggle(key) => {
                let catalog = self.meeting_catalog();
                if meeting::toggle_selection(&mut self.meeting.selection, &catalog, &key) {
                    if self.meeting.focus.as_deref() == Some(key.as_str()) {
                        self.meeting.focus = None;
                    }
                    self.meeting_resync(window, cx);
                }
            }
            #[cfg(feature = "native-voice")]
            UiAction::MeetingOnly(key) => {
                let catalog = self.meeting_catalog();
                meeting::only_selection(&mut self.meeting.selection, &catalog, &key);
                self.meeting.focus = Some(key);
                self.meeting_resync(window, cx);
            }
            #[cfg(feature = "native-voice")]
            UiAction::MeetingAll => {
                let catalog = self.meeting_catalog();
                meeting::toggle_all(&mut self.meeting.selection, &catalog);
                self.meeting.focus = None;
                self.meeting_resync(window, cx);
            }
            #[cfg(feature = "native-voice")]
            UiAction::MeetingFocus(key) => {
                self.meeting.focus = Some(key);
                self.meeting_resync(window, cx);
            }
            #[cfg(feature = "native-voice")]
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

    /// Fenêtre du lecteur : même volume que les sons et vidéos du fil.
    fn start_player(&mut self, path: PathBuf, offset: u64) {
        self.start_player_gain(path, offset, self.preferences.video_volume);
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

    /// Pousse les pseudos Matrix connus au moteur vocal : l'overlay des mèmes
    /// affiche le nom du salon, jamais l'identifiant LiveKit.
    #[cfg(feature = "native-voice")]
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
        // Le salon vocal courant passe en dernier : ses pseudos l'emportent.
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

    fn voice_action(&mut self, action: UiAction, window: &mut Window, cx: &mut Context<Self>) {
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
                UiAction::Camera => self.camera_button_action(window, cx),
                UiAction::CameraDevice(id) => {
                    self.select_camera_device(id.clone(), window, cx)
                }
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
                _ => {}
            }
            return;
        }
        #[cfg(feature = "native-voice")]
        {
            use crate::voice::VoiceCommand;
            // La caméra ouvre une modale : ces gestes ont besoin de la
            // fenêtre et ne se réduisent pas à une commande vocale.
            match action {
                UiAction::Camera => {
                    self.camera_button_action(window, cx);
                    return;
                }
                UiAction::CameraDevice(id) => {
                    self.select_camera_device(id.clone(), window, cx);
                    return;
                }
                UiAction::CameraActivate => {
                    self.activate_camera(window, cx);
                    return;
                }
                UiAction::CameraRetry => {
                    self.retry_camera_preview(window, cx);
                    return;
                }
                UiAction::CameraModalClose => {
                    self.close_camera_modal(window, cx);
                    return;
                }
                UiAction::CameraEffectsToggle => {
                    if let Some(modal) = self.camera_modal.as_mut() {
                        modal.effects_open = !modal.effects_open;
                    }
                    self.start_camera_effects_poll(window, cx);
                    cx.notify();
                    return;
                }
                UiAction::CameraEffectsOpen => {
                    self.open_camera_effects(window, cx);
                    return;
                }
                UiAction::CameraEffectTab(index) => {
                    if let Some(modal) = self.camera_modal.as_mut() {
                        modal.effects_tab = index.min(3);
                    }
                    cx.notify();
                    return;
                }
                UiAction::CameraBlurStep(delta) => {
                    self.adjust_camera_blur(delta, cx);
                    return;
                }
                UiAction::CameraEffectsReset => {
                    self.reset_camera_effects(cx);
                    return;
                }
                UiAction::CameraEnlarge(key) => {
                    self.camera_expanded = Some(key);
                    self.sync_video_view();
                    cx.notify();
                    return;
                }
                UiAction::CameraCloseEnlarged => {
                    self.camera_expanded = None;
                    self.sync_video_view();
                    cx.notify();
                    return;
                }
                _ => {}
            }
            let command = match action {
                UiAction::JoinVoice(room) => {
                    // Nouvelle session : le moteur repart sans vidéo masquée
                    // (un départ forcé ne passe pas par LeaveVoice).
                    self.hidden_shares.clear();
                    self.voice_kick = None;
                    VoiceCommand::Join(room)
                }
                UiAction::LeaveVoice => {
                    // Le moteur oublie les vidéos masquées en quittant.
                    self.hidden_shares.clear();
                    VoiceCommand::Leave
                }
                UiAction::CancelVoiceReprise => VoiceCommand::CancelReprise,
                UiAction::Mute => VoiceCommand::Mute(!self.voice.muted),
                UiAction::Deafen => VoiceCommand::Deafen(!self.voice.deafened),
                UiAction::Share => VoiceCommand::Share,
                UiAction::Camera => VoiceCommand::Camera,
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
        #[cfg(not(feature = "native-voice"))]
        {
            let _ = action;
            self.set_error(t("gpui.ui.this_build_does_not_include_the_voice_engine").into());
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
                let room_changed = self.voice.room != state.room;
                if room_changed && self.camera_modal.is_some() {
                    // Le moteur a invalidé la tentative avec la génération de
                    // session : aucun arrêt à renvoyer, on libère seulement la
                    // surface et son image.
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
                            // Retenir la géométrie du PiP avant de le fermer.
                            view.save_geometry(window, cx);
                            window.remove_window();
                        });
                    }
                    // Quitter le vocal referme la réunion et oublie sa
                    // sélection : rien ne reste à afficher.
                    self.meeting = meeting::MeetingState::default();
                    self.meeting_gesture = None;
                }
                let room_changed = self.voice.room != state.room;
                self.voice = state;
                if room_changed {
                    self.suspended_streams.clear();
                    self.sync_voice_display_names();
                    // Le module Transcription repart sur Direct et referme son
                    // menu ; un changement de vocal ne réutilise ni le détail
                    // ni la session du précédent.
                    self.transcript_ui_room = None;
                    self.transcript_tab_history = false;
                    self.transcript_viewed = None;
                    self.cancel_transcript_end();
                    self.transcript_history.clear();
                    self.transcript_summary_reset();
                    if let Some(room) = self.transcript_voice_room() {
                        if !self.preview_mode {
                            self.request_transcript_history(room);
                        }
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
                if reset_image {
                    if let Some(old) = self.camera_image.take() {
                        let _ = window.drop_image(old);
                    }
                }
                cx.notify();
            }
            VoiceEvent::CameraEffectsApplied { version, settings } => {
                let value = serde_json::to_value(settings).unwrap_or_default();
                if self.camera_effects.applied(version, value.clone()) {
                    self.preferences.camera_settings = value;
                    // Un succès intermédiaire (une demande plus récente est
                    // déjà partie) confirme le moteur et se persiste, mais il
                    // ne doit pas effacer l'erreur de la dernière demande.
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
                    // rien n'est persisté : la dernière configuration confirmée
                    // reste celle des préférences.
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
                    // Production : le moteur fait foi sur l'admission d'une
                    // frame distante (flux suspendu, piste remplacée, stream
                    // retiré). La piste locale n'est pas dans son catalogue :
                    // elle reste régie par la garde caméra L3 ci-dessous.
                    // En aperçu, les frames synthétiques du harnais passent.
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
                    // Une caméra n'est peinte que si sa piste courante est
                    // active et, pour la piste locale, réellement publiée :
                    // une frame tardive ne repeint jamais l'ancienne image
                    // dans la bande, le panneau ou le PiP.
                    if key.starts_with("camera:") && !self.camera_key_admitted(&key) {
                        continue;
                    }
                    // Une frame reçue est la reprise d'un flux suspendu.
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
                        // Le PiP ne lit pas les préférences au rendu : on lui
                        // recopie l'état du son à chaque trame.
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
                // Budget réseau : les pixels partent, pas le flux. La clé
                // reste au catalogue, dans la sélection et dans le PiP ; les
                // images sont détruites dans tous les atlas concernés.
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
                #[cfg(feature = "native-voice")]
                let was_camera = key.starts_with("camera:");
                self.suspended_streams.remove(&key);
                // Fin ou mute : le flux quitte aussi le catalogue local en
                // attendant le prochain instantané, sinon une tuile morte
                // resterait sélectionnable jusqu'à lui.
                self.voice.video_streams.retain(|info| info.key != key);
                #[cfg(feature = "native-voice")]
                if self.camera_expanded.as_deref() == Some(key.as_str()) {
                    self.camera_expanded = None;
                }
                if self.fullscreen_share.as_deref() == Some(key.as_str()) {
                    // Fin réelle : le plein écran ne reste pas sur un
                    // placeholder, contrairement à une suspension de budget.
                    self.fullscreen_share = None;
                    if window.is_fullscreen() {
                        window.toggle_fullscreen();
                    }
                }
                if let Some(handle) = self.popouts.remove(&key) {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                if let Some(handle) = self.pips.remove(&key) {
                    // Incrustation en mosaïque : la fenêtre reste tant qu'un
                    // autre partage y est affiché.
                    let _ = handle.update(cx, |view, window, cx| {
                        if view.remove(&key, window, cx) {
                            window.remove_window();
                        }
                    });
                }
                if let Some(image) = self.videos.remove(&key) {
                    let _ = window.drop_image(image);
                }
                #[cfg(feature = "native-voice")]
                if was_camera {
                    // Un mute/retrait ne produit aucune frame suivante : la
                    // bande et la tuile doivent disparaître sans l'attendre.
                    cx.notify();
                }
                self.sync_video_view();
            }
            VoiceEvent::Devices(devices) => {
                // Les réglages listent aussi les caméras ; la jonction à un
                // salon vocal, seulement l'audio.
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
                // Fin publiée et acquittée par le service vocal : le panneau
                // montre l'état terminé sans attendre l'écho Matrix. L'écho
                // garde le même id et ne rejoue rien.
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

/// Sans le moteur voix, aucune réunion n'existe : les panneaux de partage
/// gardent toutes leurs clés.
#[cfg(not(feature = "native-voice"))]
impl SionApp {
    pub(super) fn meeting_owns(&self, _key: &str) -> bool {
        false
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
            #[cfg(feature = "native-voice")]
            video_frames: self.videos.len() + self.background_frames.len(),
            #[cfg(not(feature = "native-voice"))]
            video_frames: self.background_frames.len(),
        });
    }
}

impl Render for SionApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(debug_assertions)]
        let frame_started = Instant::now();
        // Relevé `[resources]` : ce que l'atlas de GPUI tient en VRAM et ce
        // que les caches d'images tiennent en RAM, toutes les 30 s, même
        // quand la fenêtre ne redessine pas.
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
        // Une clé disparue ou un départ referme la réunion avant de peindre :
        // aucune tuile ni image obsolète ne survit à la frame suivante.
        #[cfg(feature = "native-voice")]
        {
            let _span = frame_trace::span("meeting_sync");
            self.meeting_sync(window, cx);
        }
        // Autocomplétion du composeur : Entrée, Tab, haut/bas et Échap sont
        // liés par l'Input dans son propre contexte, donc distribués comme des
        // actions avant tout écouteur d'élément. Seule une interception au
        // niveau de l'application les lit avant, et `stop_propagation` y
        // empêche l'envoi du message ou l'insertion d'un saut de ligne.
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
            // Panneau Paramètres : ses clés ne sont pas volatiles frame à
            // frame, mais elles doivent disparaître quand le panneau se
            // referme — sinon une saisie tardive de `preview-layout.json`
            // continue de le croire monté (le contrôle de fermeture du
            // harnais caméra lit exactement cette absence).
            let settings_open = self.overlay.as_ref().is_some_and(|overlay| {
                matches!(&overlay.kind, OverlayKind::Page(page) if page.settings_panel())
            });
            // Trace de rectangles : les clés des surfaces volatiles (menus,
            // fenêtres, listes) repartent de zéro à chaque frame ; celles qui
            // restent peintes sont réécrites par `record_bounds`.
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
                    // Cartes de son du fil et contrôles de la fenêtre du
                    // lecteur : présents tant qu'ils sont peints.
                    && !k.starts_with("audio-")
                    && !k.starts_with("player-")
                    // Lignes d'appareils et bannière de vérification :
                    // réécrites tant qu'elles sont peintes, purgées sinon.
                    && !k.starts_with("device-row-")
                    && !k.starts_with("device-current-")
                    && !k.starts_with("device-remove-")
                    && !k.starts_with("verification-")
                    && !k.starts_with("login-qr-")
                    // Annuaire, demandes d'accès d'Espace et assistant
                    // d'accueil : montés avec leur surface, purgés ensuite.
                    && !k.starts_with("directory-")
                    && !k.starts_with("space-knock-")
                    && k != "space-directory"
                    && !k.starts_with("onboarding-")
                    // Connexion, inscription et attente de validation : un
                    // écran remplace l'autre (volet masqué en fenêtre
                    // étroite, étapes), les clés du précédent disparaissent.
                    && !k.starts_with("login-")
                    && !k.starts_with("register-")
                    && !k.starts_with("pending-")
                    && k != "login"
                    && k != "registration"
                    // Invite de bannière vide / voile de survol : l'un
                    // remplace l'autre quand une bannière est posée.
                    && !k.starts_with("account-banner-")
                    && k != "dialog"
                    // Lightbox image : toutes ses sondes sont volatiles et
                    // doivent disparaître dès que le voile se referme.
                    && !k.starts_with("viewer-")
                    // Éditeur de recadrage : monté seulement à l'ouverture,
                    // ses contrôles doivent disparaître du fichier ensuite.
                    && !k.starts_with("crop-")
                    && !k.starts_with("image-cropper")
                    // Modale caméra : contrôles montés/démontés avec elle.
                    && !k.starts_with("camera-")
                    // Contrôles de partage (volume, onglets, plein écran) :
                    // réécrits tant qu'ils sont montés, purgés sinon.
                    && !k.starts_with("share-")
                    && !k.starts_with("meeting-")
                    // Formulaire Voix inline : ses sondes de surface et ses
                    // contrôles sont persistants tant qu'il est ouvert. Une
                    // frame qui ne repeint pas le formulaire ne doit pas les
                    // faire disparaître (faux négatif du harnais) ; les
                    // fermetures et changements de modèle passent par
                    // `voice_panel_purger_sondes*`. Seules les lignes d'état
                    // volatiles restent purgées à chaque frame.
                    && k != "voice-reason"
                    && k != "voice-error"
                    && k != "global-error"
                    && k != "error-message"
                    && k != "dismiss-error"
                    && k != "error-banner-witness"
                    && !k.starts_with("setting-share-")
                    && !k.starts_with("settings-share-")
                    // Panneau Paramètres fermé : ses contrôles ne sont plus
                    // peints, leurs anciens rectangles ne doivent pas rester.
                    && (settings_open || !k.starts_with("settings-"))
                    // Bouton ⋯ de l'en-tête : monté seulement pour un
                    // gestionnaire ou pendant un partage, purgé sinon.
                    && k != "room-settings"
                    // Menu et fenêtre d'un salon : réécrits tant qu'ils sont
                    // montés, purgés dès qu'ils se referment.
                    && !k.starts_with("room-menu")
                    && !k.starts_with("roomdlg-")
                    // Lignes de salon : réécrites tant qu'elles sont peintes,
                    // purgées sinon (un salon quitté ne doit pas rester dans
                    // la trace des rectangles).
                    && !k.starts_with("channel-row-")
                    && !k.starts_with("compact-room-")
                    // Bouton Accueil et son « + » : présents seulement tant
                    // qu'il existe des salons hors Espace.
                    && !matches!(
                        k.as_str(),
                        "home" | "home-selected" | "home-badge" | "home-discover" | "compact-discover"
                    )
                    && k != "room-avatar"
                    && k != "room-avatar-badge"
                    && !k.starts_with("clean-dms")
                    // Titre et compteur d'un module : réécrits chaque frame
                    // tant que la carte est montée, purgés sinon.
                    && !k.starts_with("panel-title-")
                    && !k.starts_with("panel-count-")
                    && !k.starts_with("panel-menu-")
                    && !k.starts_with("panel-close-")
                    && !k.starts_with("panel-header-")
                    // Aperçu de glisser : rectangle de destination et carte
                    // de 230 px, absents dès que le geste s'arrête.
                    && k != "drop-preview"
                    && k != "drag-card"
                    && !k.starts_with("pending-file")
                    && !k.starts_with("remove-attachment-")
                    && !k.starts_with("retry-attachment-")
                    && !k.starts_with("draft-thumbnail-")
                    && !k.starts_with("draft-meta-")
                    && !k.starts_with("message-preview-")
                    // Menu contextuel d'espace : quelques clés seulement, et il
                    // disparaît sans passer par une action dédiée.
                    && !k.starts_with("space-menu")
                    // « Choisir des salons » : lignes et badges réécrits tant
                    // que la fenêtre est peinte, purgés dès qu'elle se ferme.
                    && !k.starts_with("choose-")
                    // Liste de mentions/smileys du composeur : recréée à chaque
                    // frame où elle est peinte, absente sinon.
                    && !k.starts_with("autocomplete-")
                    // Formulaire de sondage : une ligne retirée disparaît du
                    // formulaire, donc sa trace doit disparaître aussi — sinon
                    // `answers()` du harnais continue de compter la ligne
                    // supprimée et lit « Retrait sans effet ».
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
            #[cfg(feature = "native-voice")]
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
            // Fondu à l'arrivée : la reprise de session ne « saute » pas de
            // l'écran d'ouverture (ou du formulaire) à l'espace complet.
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
                    // Un clic ailleurs referme le menu d'espace.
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
                #[cfg(feature = "native-voice")]
                this.move_meeting(event, window, cx);
                this.image_pan_move(event.position, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.inline_release(window, cx);
                    this.image_pan_release(window, cx);
                    let resized = this.resizing.take().is_some();
                    // La position de relâchement est appliquée avant de
                    // terminer le geste : les mouvements de la dernière frame
                    // sont coalescés, donc perdus autrement.
                    let shared = this.release_share(event.position, window, cx);
                    #[cfg(feature = "native-voice")]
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
                    #[cfg(feature = "native-voice")]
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
                // Échap pendant une capture de touche : annule la capture
                // seulement (la liaison passe avant `capture_key_down`).
                if this.cancel_key_capture() {
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.update_notes_open() {
                    // Les notes de mise à jour sont peintes au-dessus de tout.
                    this.close_update_notes();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.downloads.open {
                    // Le centre de téléchargements se referme d'abord.
                    this.close_downloads();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if this.camera_modal.is_some() {
                    // Échap ferme l'aperçu privé avant toute autre surface.
                    this.close_camera_modal(window, cx);
                    cx.stop_propagation();
                    return;
                }
                #[cfg(feature = "native-voice")]
                if this.camera_expanded.take().is_some() {
                    // L'agrandissement d'une caméra se referme avant le
                    // panneau, le plein écran ou la modale suivante.
                    this.sync_video_view();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                #[cfg(feature = "native-voice")]
                if this.meeting.mode == meeting::MeetingMode::Internal {
                    // Échap referme la carte de réunion, puis rend les flux
                    // au chat (comme la croix de `CameraFloating`).
                    this.meeting_close(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if cx.stop_active_drag(window) {
                    this.drop_target = None;
                    cx.notify();
                } else if this.transcript_summary_open() {
                    // Échap referme la carte du compte-rendu (et annule une
                    // génération en vol) avant le menu ⋯ et le module focalisé.
                    this.transcript_summary_close(cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if this.transcript_end_confirm {
                    // Échap referme d'abord le menu ⋯ flottant, avant le
                    // module focalisé ou le plein écran.
                    this.cancel_transcript_end();
                    cx.notify();
                    cx.stop_propagation();
                } else if this.board_library.is_some() && this.fullscreen_share.is_none() {
                    this.act(UiAction::Close, window, cx);
                    cx.stop_propagation();
                } else if let Some(panel) = this.focused_panel(window) {
                    // Échap ferme le module dont la croix a le focus
                    // (`PanneauLateral.tsx:40-52`). GPUI résout les raccourcis
                    // avant les écouteurs d'élément : c'est donc ce binding
                    // global qui doit céder le pas, pas un `on_key_down` de la
                    // carte. Sans module focalisé, Échap garde son rôle
                    // habituel (glisser, plein écran, modale).
                    this.act(UiAction::Panel(panel), window, cx);
                    cx.stop_propagation();
                } else if let Some(key) = this.fullscreen_share.take() {
                    this.backend.voice.net.lock_or_recover().remove(&key);
                    // Garde : on ne sort du plein écran que si la fenêtre l'est
                    // encore. Sans ça, si l'overlay a déjà été fermé par clic
                    // (qui appelle toggle_fullscreen lui-même), un Échap suivant
                    // RE-passerait la fenêtre en plein écran.
                    if window.is_fullscreen() {
                        window.toggle_fullscreen();
                    }
                    this.sync_video_view();
                    cx.notify();
                } else if window.is_fullscreen() {
                    // Plein écran fenêtre sans overlay share : sortir quand même
                    // (cas d'un plein écran de lecteur inline, par exemple).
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
                if this.board_shortcut_capture.is_some() {
                    if this.capture_board_key(key, cx.platform_info().os) {
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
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
                    // Voix, bascules des boards, sons et mèmes : une touche
                    // ne sert qu'une fois (board_shortcuts.rs).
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
                            .dispatch(Action::Shortcuts(this.preferences.clone()));
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.is_held {
                    return;
                }
                // Modale d'aperçu : Tab ne sort jamais de la fenêtre et aucune
                // touche n'active un contrôle par défaut. Échap annule.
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
                // Fenêtre du lecteur : les touches du lecteur du fil.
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
                // Découpeur (sons, mèmes, vidéo du chat) : ses touches quand
                // aucun champ n'a le focus (un nom se tape toujours).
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
                // Sons, mèmes et bascules : par la fenêtre sans raccourcis
                // globaux, ou quand le système a refusé cette touche-là.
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
        // Fenêtre Administration : sous les formulaires (création de salon,
        // confirmations), qui s'ouvrent par-dessus elle.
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
        // Bandeau d'état : au-dessus de tout le contenu, jamais cliquable.
        root = root.child(self.render_connection_banner());
        // Peinte après le panneau Compte : une demande de vérification ne doit
        // jamais être masquée par le panneau qu'elle vient justement alerter.
        root = root.child(self.render_verification_banner(window, cx));
        root = root.child(self.render_downloads_panel(window, cx));
        // Sous les menus et les modales peints ensuite : la bulle ne masque
        // jamais ce que l'on vient d'ouvrir.
        root = root.child(self.render_update_bubble(window, cx));
        root = root.child(self.render_pending_link_notice(window, cx));
        root = root.child(self.render_voice_hover(window, cx));
        #[cfg(feature = "native-voice")]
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
            // Témoin interactif sous la carte : prouve l'absence de clic
            // traversant vers un hitbox placé dessous.
            root = root.child(self.render_error_witness(window));
        }
        if self.error.is_some() {
            root = root.child(self.render_error_banner(window, cx));
        } else if let Some((message, since)) = self.notice.clone() {
            let left = Duration::from_secs(5).saturating_sub(since.elapsed());
            if !left.is_zero() {
                // Sans repaint à l'échéance, la notice resterait affichée
                // jusqu'au prochain événement de l'interface.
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
            #[cfg(feature = "native-voice")]
            let (muted, deafened) = (self.voice.muted, self.voice.deafened);
            #[cfg(not(feature = "native-voice"))]
            let (muted, deafened) = (false, false);
            // Sortir ce JSON du macro géant : y ajouter des champs faisait
            // dépasser la limite de récursion de `json!` à la compilation.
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
            // Champ ajouté hors du macro : un champ de plus dans le `json!`
            // géant dépassait la limite de récursion du crate.
            interactions["blocking_overlay"] = json!(blocking_overlay);
            // Fond animé : présentation de la fenêtre et pause qui en découle.
            interactions["window_visible"] = json!(window.is_visible());
            interactions["backgrounds_paused"] =
                json!(self.background_players.values().any(|p| p.paused()));
            // Fenêtre Paramètres : rubrique affichée et page chargée (null
            // fenêtre fermée), pour les harnais.
            interactions["settings"] = json!(self.overlay.as_ref().and_then(|o| match &o.kind {
                OverlayKind::Page(page) if page.settings_panel() => Some(json!({
                    "section": self.settings_section.id(),
                    "page": format!("{page:?}"),
                })),
                _ => None,
            }));
            // Champ de formulaire qui a le focus : le harnais vérifie qu'un
            // geste amène bien la saisie au bon endroit.
            interactions["focused_field"] = json!(self.overlay.as_ref().and_then(|o| {
                o.fields
                    .iter()
                    .find(|f| f.input.focus_handle(cx).is_focused(window))
                    .map(|f| f.key)
            }));
            // État de « Copier l'image » : le harnais vérifie la confirmation
            // corrélée à sa requête, puis son retour après 1,5 s.
            interactions["image_copy"] = json!(self
                .image_copy
                .as_ref()
                .map(|(request, url, done)| json!({"request": request, "url": url, "done": done})));
            interactions["popup"] = self.popup_status();
            interactions["error"] = json!(self.error);
            interactions["login"] = self.login.status();
            interactions["login_fields"] = self.login_fields_status(cx);
            interactions["register"] = json!(self.register);
            // Autocomplétion du composeur : requête, entrée active et liste
            // affichée, pour que le harnais juge le filtrage et l'insertion.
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
            // Sondes d'occlusion : la molette au-dessus d'une fenêtre modale
            // doit déplacer son propre contenu, jamais le fil ou la liste
            // derrière. `check-gpui-modals.py` compare ces offsets.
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
            // Liens d'invitation (incoming_links.rs) : où l'on est, ce qui
            // attend, et les salons et espaces rejoints que le harnais vise.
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
        // Menu contextuel d'espace : peint à la racine et en dernier, sinon il
        // est rogné par le rail et passe derrière les colonnes.
        if let Some((espace, position)) = self.space_menu.clone() {
            let fenetre = window.viewport_size();
            root = root.child(gpui::deferred(
                self.render_space_menu(&espace, position, fenetre, cx),
            ));
        }
        // Menu contextuel d'un salon : même racine, sinon le rail le rogne.
        if let Some((salon, position)) = self.room_menu.clone() {
            let fenetre = window.viewport_size();
            root = root.child(gpui::deferred(
                self.render_room_menu(&salon, position, fenetre, cx),
            ));
        }
        // « Choisir des salons », ouvert depuis l'onglet Salons.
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
                        // Le clic dans la fenêtre ne doit pas la refermer.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        // Bloquer la propagation du scroll pour qu'il n'affecte pas
                        // le contenu derrière (le chat).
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
                                // Icône de l'espace : tuile 36 px, même style
                                // que le header Tauri (.sion-espaces-entete-icone).
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .size(px(36.))
                                        .rounded(px(10.))
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg({
                                            let mut c = p.accent_container;
                                            c.a = 0.15;
                                            c
                                        })
                                        .text_color(p.accent)
                                        .child(self.bare_tile(
                                            espace_icon.as_deref(),
                                            &espace_nom,
                                            36.,
                                            false,
                                        )),
                                )
                                // Titre + nom de l'espace en sous-titre.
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
        // Fenêtre « Gérer l'Espace » : six onglets, au niveau racine.
        if self.space_dialog.is_some() {
            root = root.child(gpui::deferred(self.render_space_dialog(cx)));
        }
        // Assistant d'accueil : sous « Ajouter un Espace » et le recadreur,
        // qu'il ouvre lui-même (créer mon espace, photo de profil).
        if self.onboarding.is_some() {
            root = root.child(gpui::deferred(self.render_onboarding(window, cx)));
        }
        // Modale « Ajouter un Espace » : au-dessus du rail, sous le recadreur.
        if self.add_space.is_some() {
            root = root.child(gpui::deferred(self.render_add_space(window, cx)));
        }
        // Fenêtre « Paramètres du salon » : même anatomie que celle des espaces.
        if self.room_dialog.is_some() {
            root = root.child(gpui::deferred(self.render_room_dialog(cx)));
        }
        // Nettoyage des conversations privées vides : confirmation au-dessus.
        if self.clean_dms.is_some() {
            root = root.child(gpui::deferred(self.render_clean_dms(cx)));
        }
        // Fenêtre d'options de partage : au niveau racine, comme celle des
        // espaces (scrim, clic dehors, Échap). Pas de `deferred` ici : le menu
        // déroulant du codec est un popover qui diffère déjà son dessin, et un
        // `deferred` imbriqué panique GPUI (« cannot call defer_draw during
        // deferred drawing »).
        if self.share_options.is_some() {
            root = root.child(self.render_share_options(cx));
        }
        // Éditeur de recadrage : au niveau racine, au-dessus de la surface qui
        // l'a ouvert (panneau Compte, fenêtre d'espace, paramètres du salon).
        // `deferred` le place après la fenêtre d'espace, elle-même différée :
        // sans cela son scrim reste au-dessus et avale les clics du recadreur.
        if self.crop.is_some() {
            root = root.child(gpui::deferred(self.render_image_cropper(window, cx)));
        }
        // Modale d'aperçu privé : dernière surface peinte, sans `deferred` à
        // cause du menu déroulant des caméras (popover déjà différé).
        #[cfg(feature = "native-voice")]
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

/// Salon de session de transcription : privé, sans contenu de transcription
/// dans le salon vocal. Il ne doit apparaître dans aucune liste de salons, ne
/// compter aucun non-lu et ne jamais notifier. Prédicat unique, réutilisé par
/// tous les sites (rail, compteurs, notifications, listes de réglages).
pub(crate) fn salon_masque(salon: &Salon) -> bool {
    salon.is_transcript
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
        // Arrêter les lecteurs **avant** de supprimer les imports : sous
        // Windows, le lecteur natif tient le mp4 préparé et un unlink tenté
        // d'abord échouerait. `Player::stop` ne bloque pas l'interface ; les
        // suppressions qui suivent retentent les verrous transitoires.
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
        // Fermeture normale (Ctrl+Q ou gestionnaire de fenêtre) : le backend a
        // déjà fermé ses événements, donc `Action::DiscardImport` ne serait
        // jamais exécuté. Les chemins exacts du brouillon sont supprimés ici,
        // synchroniquement, et rien d'autre : ni `cache/imports` en entier, ni
        // un original, ni le fichier d'une autre instance.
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
        // Premier passage dans ce salon : on remonte.
        assert!(history_fill_progressed(None, "!mp:sion.test", &oldest));
        let last = ("!mp:sion.test".to_owned(), oldest.clone());
        // La page n'a rien apporté de plus ancien (ou son fil n'est pas
        // encore arrivé) : on s'arrête, même si un message arrive en direct.
        timeline.messages.push(timeline.messages[2].clone());
        assert!(!history_fill_progressed(Some(&last), "!mp:sion.test", &oldest_message(Some(&timeline))));
        // Un message plus ancien est arrivé : on continue.
        timeline.messages.insert(0, timeline.messages[1].clone());
        timeline.messages[0].event_id = "$plus-ancien".into();
        assert!(history_fill_progressed(Some(&last), "!mp:sion.test", &oldest_message(Some(&timeline))));
        // Un autre salon n'hérite pas de l'arrêt.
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

    /// Chaque page du produit avec son camp attendu : `true` = panneau
    /// latéral non modal (le chat reste utilisable), `false` = page modale.
    /// La liste est écrite à la main, pas déduite de `settings_panel()` :
    /// le test doit échouer si une page change de camp par accident.
    fn pages() -> Vec<(Page, bool)> {
        // Notifications (aperçu) ne s'ajoute qu'en debug.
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

    /// Chaque `OverlayKind` constructible sans décodeur : Paramètres et Compte
    /// laissent le chat utilisable, toute modale le coupe. `Player` exige un
    /// fichier et un décodeur réels ; il partage le bras modal du match
    /// exhaustif de `blocks_chat`.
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

/// Reprise de session : le bouton du formulaire (`render_login` :
/// `login_busy || restoring`) ne doit jamais rester bloqué sur
/// « Connexion en cours… ».
#[cfg(test)]
mod restore_finished_tests {
    use super::{reprise_terminee, restoring_connexion};
    use sion_matrix::EtatConnexion;

    /// Les champs de `SionApp` qui décident du bouton, plus `connection` qui
    /// distingue le premier `Deconnecte` du watch des suivants.
    struct Formulaire {
        connection: EtatConnexion,
        restoring: bool,
        login_busy: bool,
        session_ouverte: bool,
        /// `session_connue` au dernier changement d'état.
        connue: bool,
    }

    impl Formulaire {
        /// État du constructeur : `restoring: true` jusqu'à la réponse de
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

        /// Branche `Event::Connection` de `SionApp::receive`.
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

        /// Règle exacte du bouton principal de `render_login`.
        fn occupe(&self) -> bool {
            self.login_busy || self.restoring
        }
    }

    #[test]
    fn un_profil_vierge_rend_le_formulaire_apres_une_reprise_sans_session() {
        let mut app = Formulaire::vierge();
        // Premier événement du watch, avant la réponse de Restore.
        app.connexion(EtatConnexion::Deconnecte);
        assert!(app.occupe(), "la reprise en cours garde le bouton désactivé");
        // `reprendre()` a fait `send_replace(Deconnecte)`, puis répondu
        // `Ok(false)` : aucune session à reprendre.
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
        // `RestoreFinished(resumed = true)` arrive avant ou après `Connecte` :
        // il ne doit jamais couper la reprise en cours.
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
        // Arrivée tardive : ne rallume jamais le bouton.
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
        // Coupure et retour du réseau : toujours la même session.
        app.connexion(EtatConnexion::Erreur { message: "réseau".into() });
        app.connexion(moi());
        assert!(app.connue);
        // Déconnexion, puis entrée par QR, page ou mot de passe.
        app.connexion(EtatConnexion::Deconnecte);
        app.connexion(EtatConnexion::Connexion);
        app.connexion(moi());
        assert!(!app.connue);
    }
}
