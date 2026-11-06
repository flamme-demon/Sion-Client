use gpui_component::Icon;

#[derive(Clone, Copy)]
pub(super) enum IconName {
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
}

impl From<IconName> for Icon {
    fn from(name: IconName) -> Self {
        let path = match name {
            IconName::PanelLeft => "icons/panel-left.svg",
            IconName::House => "sion/house.svg",
            IconName::MessageCircle => "sion/message.svg",
            IconName::Users => "sion/users.svg",
            IconName::Plus => "icons/plus.svg",
            IconName::Search => "icons/search.svg",
            IconName::Settings => "icons/settings.svg",
            IconName::Ellipsis => "icons/ellipsis.svg",
            IconName::Volume2 => "sion/volume.svg",
            IconName::Hash => "sion/hash.svg",
            IconName::Phone => "sion/phone.svg",
            IconName::PhoneOff => "sion/phone-off.svg",
            IconName::X => "icons/close.svg",
            IconName::Download => "sion/download.svg",
            IconName::Paperclip => "sion/paperclip.svg",
            IconName::Trash => "sion/trash.svg",
            IconName::RefreshCw => "sion/refresh.svg",
        };
        Icon::empty().path(path)
    }
}
