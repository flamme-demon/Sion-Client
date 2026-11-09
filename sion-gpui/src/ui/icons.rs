use gpui_component::Icon;

#[derive(Clone, Copy)]
pub(super) enum IconName {
    Play,
    Pause,
    Maximize,
    Minimize,
    VolumeOff,
    Smartphone,
    Image,
    Copy,
    PanelLeft,
    House,
    MessageCircle,
    Users,
    Plus,
    Search,
    Settings,
    Ellipsis,
    Volume2,
    Hash,
    Phone,
    PhoneOff,
    X,
    Download,
    Paperclip,
    Trash,
    RefreshCw,
    Mic,
    MicOff,
    Headphone,
    HeadphoneOff,
    Soundboard,
    Memeboard,
    Sort,
    Screen,
    Server,
    Pin,
    Send,
    Emoji,
    Video,
    Poll,
    ExpandSidebar,
    Reply,
    Crown,
    Shield,
    Pencil,
    CameraOn,
    CameraOff,
    Keyboard,
    Wrench,
}

impl IconName {
    pub(super) fn pixels(self) -> f32 {
        match self {
            Self::Mic
            | Self::MicOff
            | Self::Headphone
            | Self::HeadphoneOff
            | Self::Paperclip
            | Self::Screen
            | Self::Video
            | Self::Send
            | Self::Emoji
            | Self::PhoneOff => 18.,
            Self::MessageCircle => 24.,
            Self::ExpandSidebar => 28.,
            Self::Sort | Self::Volume2 => 14.,
            _ => 16.,
        }
    }
}

impl From<IconName> for Icon {
    fn from(name: IconName) -> Self {
        let path = match name {
            IconName::Play => "sion/play.svg",
            IconName::Pause => "sion/pause.svg",
            IconName::Maximize => "sion/maximize.svg",
            IconName::Minimize => "sion/minimize.svg",
            IconName::VolumeOff => "sion/volume-off.svg",
            IconName::Smartphone => "sion/smartphone.svg",
            IconName::Image => "sion/image.svg",
            IconName::Copy => "icons/copy.svg",
            IconName::Keyboard => "sion-real/Keyboard.svg",
            IconName::Wrench => "sion-real/Wrench.svg",
            IconName::CameraOn => "sion-real/CameraOn.svg",
            IconName::CameraOff => "sion-real/CameraOff.svg",
            IconName::Pencil => "sion-real/Pencil.svg",
            IconName::PanelLeft => "icons/panel-left.svg",
            IconName::House => "sion/house.svg",
            IconName::MessageCircle => "sion-real/DirectMessages.svg",
            IconName::Users => "sion-real/Users.svg",
            IconName::Plus => "sion-real/Plus.svg",
            IconName::Search => "icons/search.svg",
            IconName::Settings => "sion-real/Settings.svg",
            IconName::Ellipsis => "icons/ellipsis.svg",
            IconName::Volume2 => "sion-real/Speaker.svg",
            IconName::Hash => "sion-real/Hash.svg",
            IconName::Phone => "sion/phone.svg",
            IconName::PhoneOff => "sion-real/PhoneHangup.svg",
            IconName::X => "icons/close.svg",
            IconName::Download => "sion/download.svg",
            IconName::Paperclip => "sion-real/Paperclip.svg",
            IconName::Trash => "sion/trash.svg",
            IconName::RefreshCw => "sion/refresh.svg",
            IconName::Mic => "sion-real/Mic.svg",
            IconName::MicOff => "sion-real/MicOff.svg",
            IconName::Headphone => "sion-real/Headphone.svg",
            IconName::HeadphoneOff => "sion-real/HeadphoneOff.svg",
            IconName::Soundboard => "sion-real/Soundboard.svg",
            IconName::Memeboard => "sion-real/Memeboard.svg",
            IconName::Sort => "sion-real/Sort.svg",
            IconName::Screen => "sion-real/Screen.svg",
            IconName::Server => "sion-real/Server.svg",
            IconName::Pin => "sion-real/Pin.svg",
            IconName::Send => "sion-real/Send.svg",
            IconName::Emoji => "sion-real/Emoji.svg",
            IconName::Video => "sion-real/Video.svg",
            IconName::Poll => "sion-real/Poll.svg",
            IconName::ExpandSidebar => "sion-real/ExpandSidebar.svg",
            IconName::Reply => "sion-real/Reply.svg",
            IconName::Crown => "sion-real/Crown.svg",
            IconName::Shield => "sion-real/Shield.svg",
        };
        Icon::empty().path(path)
    }
}
