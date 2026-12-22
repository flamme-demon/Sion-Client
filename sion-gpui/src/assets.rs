use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let original: Option<&'static [u8]> = match path {
            "sion/logo-texte.webp" => Some(include_bytes!("../../public/branding/logo-texte.webp")),
            "sion/demarrage-mobile.webp" => {
                Some(include_bytes!("../../public/branding/demarrage-mobile.webp"))
            }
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
            "sion-real/Mouse.svg" => Some(include_bytes!("../assets/icons/Mouse.svg")),
            "sion-real/MouseOff.svg" => Some(include_bytes!("../assets/icons/MouseOff.svg")),
            "sion-real/PictureInPicture.svg" => {
                Some(include_bytes!("../assets/icons/PictureInPicture.svg"))
            }
            "sion-real/Popout.svg" => Some(include_bytes!("../assets/icons/Popout.svg")),
            "sion-real/LogOut.svg" => Some(include_bytes!("../assets/icons/LogOut.svg")),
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
            "sion/qr-code.svg" => {
                "<rect x='3' y='3' width='6' height='6' rx='1'/><rect x='15' y='3' width='6' height='6' rx='1'/><rect x='3' y='15' width='6' height='6' rx='1'/><path d='M13 3v6h-1M3 12h6v1M12 12h3v3M21 12v3h-2M12 18v3h3v-2M18 18h3v3h-2'/>"
            }
            "sion/image.svg" => {
                "<rect x='3' y='3' width='18' height='18' rx='2'/><circle cx='8.5' cy='8.5' r='1.5'/><path d='m21 15-5-5L5 21'/>"
            }
            "sion/lock.svg" => {
                "<rect x='3' y='11' width='18' height='11' rx='2'/><path d='M7 11V7a5 5 0 0 1 10 0v4'/>"
            }
            "sion/key.svg" => {
                "<circle cx='7.5' cy='15.5' r='5.5'/><path d='m21 2-9.6 9.6M15.5 7.5l3 3L22 7l-3-3'/>"
            }
            "sion/monitor.svg" => "<rect x='2' y='3' width='20' height='14' rx='2'/><path d='M8 21h8M12 17v4'/>",
            "sion/ban.svg" => "<circle cx='12' cy='12' r='9'/><path d='m5.6 5.6 12.8 12.8'/>",
            "sion/camera.svg" => {
                "<path d='M4 8h3l2-3h6l2 3h3v11H4z'/><circle cx='12' cy='13' r='3.5'/>"
            }
            "sion/palette.svg" => "<circle cx='12' cy='12' r='9'/><circle cx='8' cy='10.5' r='1.2'/><circle cx='12' cy='7.5' r='1.2'/><circle cx='16' cy='10.5' r='1.2'/><path d='M12 21a2.5 2.5 0 0 1 0-5h3'/>",
            "sion/layout.svg" => "<rect x='3' y='4' width='18' height='16' rx='2'/><path d='M9 4v16M9 11h12'/>",
            "sion/globe.svg" => "<circle cx='12' cy='12' r='9'/><path d='M3 12h18M12 3c3 3.2 3 14.8 0 18M12 3c-3 3.2-3 14.8 0 18'/>",
            "sion/bell.svg" => "<path d='M6 16v-5a6 6 0 0 1 12 0v5l1.5 2h-15z'/><path d='M10 20a2 2 0 0 0 4 0'/>",
            "sion/captions.svg" => "<rect x='3' y='5' width='18' height='14' rx='2'/><path d='M7 11h4M13 11h4M7 15h7'/>",
            "sion/package.svg" => "<path d='M12 3l8 4.5v9L12 21l-8-4.5v-9z'/><path d='M4 7.5l8 4.5 8-4.5M12 12v9'/>",
            "sion/activity.svg" => "<path d='M3 12h4l3-7 4 14 3-7h4'/>",
            "sion/hard-drive.svg" => "<rect x='3' y='13' width='18' height='7' rx='2'/><path d='M5 13l2.5-8h9L19 13M7 16.5h.01'/>",
            "sion/chevron-up.svg" => "<path d='M6 15l6-6 6 6'/>",
            "sion/chevron-down-thin.svg" => "<path d='M6 9l6 6 6-6'/>",
            "sion/sliders.svg" => "<path d='M4 7h10M18 7h2M4 17h4M12 17h8'/><circle cx='16' cy='7' r='2'/><circle cx='10' cy='17' r='2'/>",
            "sion/zap.svg" => "<path d='M13 3L5 14h6l-1 7 8-11h-6z'/>",
            "sion/music.svg" => "<path d='M9 18V5l11-2v13'/><circle cx='6.5' cy='18' r='2.5'/><circle cx='17.5' cy='16' r='2.5'/>",
            "sion/upload.svg" => "<path d='M12 15V4M7 9l5-5 5 5M5 20h14'/>",
            "sion/folder.svg" => "<path d='M3 6a1 1 0 0 1 1-1h5l2 2h9a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z'/>",
            "sion/type.svg" => "<path d='M4 18L9 6l5 12M5.8 14h6.4M15 18l3-7 3 7M15.9 16h4.2'/>",
            "sion/user-x.svg" => "<circle cx='9' cy='7' r='4'/><path d='M2 21v-2a7 7 0 0 1 14 0v2M17 8l5 5M22 8l-5 5'/>",
            "sion/pause-circle.svg" => "<circle cx='12' cy='12' r='9'/><path d='M10 15V9M14 15V9'/>",
            "sion/user-plus.svg" => "<circle cx='9' cy='7' r='4'/><path d='M2 21v-2a7 7 0 0 1 14 0v2M19 8v6M16 11h6'/>",
            "sion/terminal.svg" => "<path d='m4 17 6-5-6-5M12 19h8'/>",
            "sion/mail.svg" => "<rect x='2' y='5' width='20' height='14' rx='2'/><path d='m2.5 7.5 9.5 6 9.5-6'/>",
            "sion/wifi-off.svg" => {
                "<path d='m2 2 20 20M8.5 16.5a5 5 0 0 1 7 0M5 12.9a10 10 0 0 1 5.2-2.7M19 12.9a10 10 0 0 0-2-1.5M2 8.8a15 15 0 0 1 4.2-2.6M22 8.8a15 15 0 0 0-11.3-3.8M12 20h.01'/>"
            }
            "sion/hourglass.svg" => "<path d='M6 2h12M6 22h12M7 2v4l5 6-5 6v4M17 2v4l-5 6 5 6v4'/>",
            "sion/gif.svg" => "<rect x='3' y='5' width='18' height='14' rx='2'/><path d='M10 10H8v4h2v-1.5M13 10v4M16.5 14v-4H18M16.5 12h1.2'/>",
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
            "sion/check.svg" => "<polyline points='4 12 9 17 20 7'/>",
            "sion/eye.svg" => {
                "<path d='M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z'/><circle cx='12' cy='12' r='3'/>"
            }
            "sion/eye-off.svg" => {
                "<path d='M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19M14.12 14.12a3 3 0 1 1-4.24-4.24M1 1l22 22'/>"
            }
            "sion/mosaic.svg" => {
                "<rect x='3' y='3' width='8' height='8' rx='1.5'/><rect x='13' y='3' width='8' height='8' rx='1.5'/><rect x='3' y='13' width='8' height='8' rx='1.5'/><rect x='13' y='13' width='8' height='8' rx='1.5'/>"
            }
            "sion/float.svg" => "<rect x='3' y='6' width='13' height='13' rx='2'/><path d='M21 3v6M15 9l6-6'/>",
            "sion/expand.svg" => {
                "<path d='M8 3H5a2 2 0 0 0-2 2v3M16 3h3a2 2 0 0 1 2 2v3M8 21H5a2 2 0 0 1-2-2v-3M16 21h3a2 2 0 0 0 2-2v-3'/>"
            }
            "sion/native-pip.svg" => {
                "<rect x='2' y='4' width='20' height='14' rx='2'/><rect x='12' y='11' width='9' height='6' rx='1'/><path d='M8 21h8'/>"
            }
            "sion/chevron-left.svg" => "<polyline points='15 18 9 12 15 6'/>",
            "sion/chevron-right.svg" => "<polyline points='9 18 15 12 9 6'/>",
            // Chevron de la flèche « aller tout en bas » : même trait épais que
            // le SVG de `MessageList.tsx` (strokeWidth 3), qui écrase le 2 par
            // défaut hérité du gabarit.
            "sion/chevron-down.svg" => {
                "<polyline points='6 9 12 15 18 9' stroke-width='3'/>"
            },
            "sion/history.svg" => "<path d='M3 12a9 9 0 1 0 3-6.7M3 4v5h5'/><path d='M12 8v4l3 2'/>",
            "sion/link.svg" => "<path d='M10 13a5 5 0 0 0 7 .1l3-3a5 5 0 0 0-7-7l-1.7 1.7M14 11a5 5 0 0 0-7-.1l-3 3a5 5 0 0 0 7 7l1.7-1.7'/>",
            _ => return gpui_component_assets::Assets.load(path),
        };
        Ok(Some(Cow::Owned(format!("<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='black' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'>{shape}</svg>").into_bytes())))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_component_assets::Assets.list(path)
    }
}
