use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let original: Option<&'static [u8]> = match path {
            "sion/logo-texte.webp" => Some(include_bytes!("../../public/branding/logo-texte.webp")),
            "sion-real/Keyboard.svg" => Some(include_bytes!("../assets/icons/Keyboard.svg")),
            "sion-real/Wrench.svg" => Some(include_bytes!("../assets/icons/Wrench.svg")),
            "sion-real/CameraOn.svg" => Some(include_bytes!("../assets/icons/CameraOn.svg")),
            "sion-real/CameraOff.svg" => Some(include_bytes!("../assets/icons/CameraOff.svg")),
            "sion-real/DirectMessages.svg" => {
                Some(include_bytes!("../assets/icons/DirectMessages.svg"))
            }
            "sion-real/Emoji.svg" => Some(include_bytes!("../assets/icons/Emoji.svg")),
            "sion-real/ExpandSidebar.svg" => {
                Some(include_bytes!("../assets/icons/ExpandSidebar.svg"))
            }
            "sion-real/Hash.svg" => Some(include_bytes!("../assets/icons/Hash.svg")),
            "sion-real/Headphone.svg" => Some(include_bytes!("../assets/icons/Headphone.svg")),
            "sion-real/HeadphoneOff.svg" => {
                Some(include_bytes!("../assets/icons/HeadphoneOff.svg"))
            }
            "sion-real/Memeboard.svg" => Some(include_bytes!("../assets/icons/Memeboard.svg")),
            "sion-real/Mic.svg" => Some(include_bytes!("../assets/icons/Mic.svg")),
            "sion-real/MicOff.svg" => Some(include_bytes!("../assets/icons/MicOff.svg")),
            "sion-real/Paperclip.svg" => Some(include_bytes!("../assets/icons/Paperclip.svg")),
            "sion-real/Pencil.svg" => Some(include_bytes!("../assets/icons/Pencil.svg")),
            "sion-real/PhoneHangup.svg" => Some(include_bytes!("../assets/icons/PhoneHangup.svg")),
            "sion-real/Pin.svg" => Some(include_bytes!("../assets/icons/Pin.svg")),
            "sion-real/Plus.svg" => Some(include_bytes!("../assets/icons/Plus.svg")),
            "sion-real/Poll.svg" => Some(include_bytes!("../assets/icons/Poll.svg")),
            "sion-real/Screen.svg" => Some(include_bytes!("../assets/icons/Screen.svg")),
            "sion-real/Send.svg" => Some(include_bytes!("../assets/icons/Send.svg")),
            "sion-real/Server.svg" => Some(include_bytes!("../assets/icons/Server.svg")),
            "sion-real/Settings.svg" => Some(include_bytes!("../assets/icons/Settings.svg")),
            "sion-real/Sort.svg" => Some(include_bytes!("../assets/icons/Sort.svg")),
            "sion-real/Soundboard.svg" => Some(include_bytes!("../assets/icons/Soundboard.svg")),
            "sion-real/Speaker.svg" => Some(include_bytes!("../assets/icons/Speaker.svg")),
            "sion-real/Users.svg" => Some(include_bytes!("../assets/icons/Users.svg")),
            "sion-real/Video.svg" => Some(include_bytes!("../assets/icons/Video.svg")),
            "sion-real/Reply.svg" => Some(include_bytes!("../assets/icons/Reply.svg")),
            "sion-real/Crown.svg" => Some(include_bytes!("../assets/icons/Crown.svg")),
            "sion-real/Shield.svg" => Some(include_bytes!("../assets/icons/Shield.svg")),
            _ => None,
        };
        if let Some(bytes) = original {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        let shape = match path {
            "sion/play.svg" => "<path d='m8 5 11 7-11 7z' fill='black' stroke='none'/>",
            "sion/pause.svg" => "<path d='M8 4v16M16 4v16'/>",
            "sion/maximize.svg" => "<path d='M8 3H3v5m13-5h5v5M3 16v5h5m13-5v5h-5'/>",
            "sion/minimize.svg" => "<path d='M3 8h5V3m8 0v5h5M8 21v-5H3m18 0h-5v5'/>",
            "sion/volume-off.svg" => "<path d='M11 5 6 9H3v6h3l5 4zm6 4 5 6m0-6-5 6'/>",
            "sion/smartphone.svg" => {
                "<rect x='6' y='2' width='12' height='20' rx='2'/><path d='M11 18h2'/>"
            }
            "sion/image.svg" => {
                "<rect x='3' y='3' width='18' height='18' rx='2'/><circle cx='8.5' cy='8.5' r='1.5'/><path d='m21 15-5-5L5 21'/>"
            }
            "sion/house.svg" => "<path d='m3 10 9-7 9 7v11h-6v-7H9v7H3z'/>",
            "sion/message.svg" => {
                "<path d='M21 11a9 9 0 0 1-9 9 10 10 0 0 1-4-1l-5 2 2-5a9 9 0 1 1 16-5z'/>"
            }
            "sion/users.svg" => {
                "<circle cx='9' cy='7' r='4'/><path d='M2 21v-2a7 7 0 0 1 14 0v2M17 4a4 4 0 0 1 0 8M22 21v-2a7 7 0 0 0-3-6'/>"
            }
            "sion/volume.svg" => {
                "<path d='m11 5-6 4H2v6h3l6 4zM16 8a6 6 0 0 1 0 8M19 4a11 11 0 0 1 0 16'/>"
            }
            "sion/hash.svg" => "<path d='M4 9h16M3 15h16M10 3 8 21M16 3l-2 18'/>",
            "sion/phone.svg" => {
                "<path d='M22 16v3a3 3 0 0 1-3 3C9 21 3 15 2 5a3 3 0 0 1 3-3h3l2 6-3 2a16 16 0 0 0 7 7l2-3z'/>"
            }
            "sion/phone-off.svg" => {
                "<path d='m2 2 20 20M8 8l-1 2a16 16 0 0 0 7 7l2-3 6 2v3a3 3 0 0 1-3 3C9 21 3 15 2 5V2h6l2 6'/>"
            }
            "sion/download.svg" => "<path d='M12 3v12m-5-5 5 5 5-5M3 15v6h18v-6'/>",
            "sion/paperclip.svg" => {
                "<path d='m21 11-9 9a6 6 0 0 1-9-9L13 2a4 4 0 0 1 6 6L9 18a2 2 0 0 1-3-3l9-9'/>"
            }
            "sion/trash.svg" => "<path d='M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7M14 10v7'/>",
            "sion/refresh.svg" => {
                "<path d='M20 7A9 9 0 0 0 4 6M2 2v6h6M4 17a9 9 0 0 0 16 1M22 22v-6h-6'/>"
            }
            _ => return gpui_component_assets::Assets.load(path),
        };
        Ok(Some(Cow::Owned(format!("<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='black' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'>{shape}</svg>").into_bytes())))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_component_assets::Assets.list(path)
    }
}
