//! Copy of a chat picture to the system clipboard.
//!
//! GPUI (Linux) only publishes text: `write_to_clipboard` carries no picture, so
//! another application would never read a `ClipboardItem::new_image`. Wayland
//! first through wlr-data-control (re-encoded PNG + original to keep the
//! GIF/WebP animation), arboard fallback on X11 with an owner kept alive.

use std::io::Cursor;

/// Sources to publish for a picture: the re-encoded PNG first (compatibility),
/// then the original bytes with their own MIME type when they are not a PNG
/// (keeps the GIF/WebP animation).
pub(crate) fn clipboard_sources(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    prepare_sources(bytes)
}

fn prepare_sources(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let image = image::load_from_memory(bytes)
        .map_err(|e| format!("image illisible : {e}"))?
        .to_rgba8();
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("encodage PNG : {e}"))?;
    let mut sources = vec![("image/png".to_string(), png)];
    if let Ok(format) = image::guess_format(bytes)
        && format != image::ImageFormat::Png {
            sources.push((format.to_mime_type().to_string(), bytes.to_vec()));
        }
    Ok(sources)
}

/// arboard owner kept alive: on X11 the clipboard is only served as long as the
/// owner process exists.
static PRESSE_PAPIERS: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);

pub fn copy_image_bytes(bytes: Vec<u8>) -> Result<(), String> {
    let sources = clipboard_sources(&bytes)?;
    #[cfg(target_os = "linux")]
    {
        use wl_clipboard_rs::copy::{Error as CopyError, MimeSource, MimeType, Options, Source};
        let sources = sources
            .into_iter()
            .map(|(mime, bytes)| MimeSource {
                source: Source::Bytes(bytes.into_boxed_slice()),
                mime_type: MimeType::Specific(mime),
            })
            .collect();
        match Options::new().copy_multi(sources) {
            Ok(()) => return Ok(()),
            // X11 session: no Wayland protocol, arboard fallback.
            Err(CopyError::MissingProtocol { .. }) | Err(CopyError::WaylandConnection(_)) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = sources;
    // arboard fallback (X11): it wants RGBA pixels. The decoding only happens
    // here, after the Wayland path failed, and not in the usual case.
    let image = image::load_from_memory(&bytes)
        .map_err(|e| format!("image illisible : {e}"))?
        .to_rgba8();
    let (largeur, hauteur) = image.dimensions();
    let donnees = arboard::ImageData {
        width: largeur as usize,
        height: hauteur as usize,
        bytes: std::borrow::Cow::Owned(image.into_raw()),
    };
    let mut garde = PRESSE_PAPIERS.lock().map_err(|e| e.to_string())?;
    if garde.is_none() {
        *garde = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
    }
    garde
        .as_mut()
        .expect("presse-papiers initialisé juste au-dessus")
        .set_image(donnees)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    // No `use super::*`: the GPUI prelude exports a `#[test]` attribute that
    // shadows that of the standard library.
    use super::{clipboard_sources, copy_image_bytes};

    fn png_bytes() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
        let mut png = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encodage PNG du fixture");
        png
    }

    fn gif_bytes() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 255, 0, 255]));
        let mut gif = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut gif), image::ImageFormat::Gif)
            .expect("encodage GIF du fixture");
        gif
    }

    #[test]
    fn png_publishes_a_single_png_source() {
        let sources = clipboard_sources(&png_bytes()).expect("PNG lisible");
        assert_eq!(sources.len(), 1, "un PNG ne duplique pas sa source");
        assert_eq!(sources[0].0, "image/png");
        assert_eq!(&sources[0].1[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn gif_keeps_the_original_after_the_png() {
        let sources = clipboard_sources(&gif_bytes()).expect("GIF lisible");
        assert_eq!(sources.len(), 2, "PNG + original animé");
        assert_eq!(sources[0].0, "image/png");
        assert_eq!(sources[1].0, "image/gif");
        assert_eq!(&sources[1].1[..6], b"GIF89a");
    }

    #[test]
    fn garbage_is_rejected() {
        let error = clipboard_sources(b"not an image at all").expect_err("octets invalides");
        assert!(error.starts_with("image illisible"), "{error}");
    }

    /// Real proof of the X11 fallback: publishes a 2×2 PNG through
    /// `copy_image_bytes` (Wayland removed from the environment) then reads it
    /// back with another arboard client. Ignored by default: requires an X
    /// server (`xvfb-run` is fine).
    #[test]
    #[ignore]
    fn copy_image_reaches_x11_clipboard() {
        if std::env::var_os("DISPLAY").is_none() {
            eprintln!("DISPLAY absent : test X11 ignoré");
            return;
        }
        // SAFETY: this test runs alone (`--test-threads=1`).
        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
        let png = png_bytes();
        copy_image_bytes(png).expect("copie vers le presse-papiers X11");
        let mut lecteur = arboard::Clipboard::new().expect("presse-papiers de lecture");
        let image = lecteur.get_image().expect("image relue depuis X11");
        assert_eq!((image.width, image.height), (2, 2));
    }
}
