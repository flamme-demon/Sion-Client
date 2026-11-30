//! Copie d'une image de chat vers le presse-papiers système.
//!
//! GPUI (Linux) ne publie que du texte : `write_to_clipboard` ne transporte
//! aucune image, donc `ClipboardItem::new_image` ne serait jamais lu par une
//! autre application. On reprend exactement le chemin de Tauri
//! (`copier_image_bloquant`, `src-tauri/src/lib.rs`) : Wayland d'abord via
//! wlr-data-control (PNG ré-encodé + original pour garder l'animation GIF/WebP),
//! repli arboard en X11 avec un propriétaire gardé vivant.

use std::io::Cursor;

/// Sources à publier pour une image : le PNG ré-encodé d'abord (compatibilité),
/// puis l'octet original avec son propre type MIME quand ce n'est pas un PNG
/// (préserve l'animation GIF/WebP).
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
    if let Ok(format) = image::guess_format(bytes) {
        if format != image::ImageFormat::Png {
            sources.push((format.to_mime_type().to_string(), bytes.to_vec()));
        }
    }
    Ok(sources)
}

/// Propriétaire arboard gardé vivant : en X11 le presse-papiers n'est servi
/// que tant que le processus propriétaire existe.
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
            // Session X11 : pas de protocole Wayland, repli arboard.
            Err(CopyError::MissingProtocol { .. }) | Err(CopyError::WaylandConnection(_)) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = sources;
    // Repli arboard (X11) : il veut des pixels RGBA. Le décodage n'a lieu
    // qu'ici, après l'échec de la voie Wayland, et non dans le cas nominal.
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
    // Pas de `use super::*` : le prélude GPUI exporte un attribut `#[test]`
    // qui ombre celui de la bibliothèque standard.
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

    /// Preuve réelle du repli X11 : publie une PNG 2×2 par `copy_image_bytes`
    /// (Wayland retiré de l'environnement) puis la relit par un autre client
    /// arboard. Ignoré par défaut : exige un serveur X (`xvfb-run` convient).
    #[test]
    #[ignore]
    fn copy_image_reaches_x11_clipboard() {
        if std::env::var_os("DISPLAY").is_none() {
            eprintln!("DISPLAY absent : test X11 ignoré");
            return;
        }
        // Sécurité : ce test s'exécute seul (`--test-threads=1`).
        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
        let png = png_bytes();
        copy_image_bytes(png).expect("copie vers le presse-papiers X11");
        let mut lecteur = arboard::Clipboard::new().expect("presse-papiers de lecture");
        let image = lecteur.get_image().expect("image relue depuis X11");
        assert_eq!((image.width, image.height), (2, 2));
    }
}
