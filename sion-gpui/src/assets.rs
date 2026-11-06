use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let shape = match path {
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
