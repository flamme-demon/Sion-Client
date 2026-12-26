//! Crop of a chosen picture.
//!
//! The geometry is pure and tested without an interface. At zoom 1, the picture
//! just covers the frame; one can zoom out until it is seen whole (bands of the
//! colour of its edges around it) and zoom in up to `MAX_ZOOM`. The offset is
//! bounded by the edges, and the final rectangle is expressed in the coordinates
//! of the source (it overflows the picture when zoomed out). The frame is square
//! for an avatar or a logo, 3:1 for the profile banner. The interface only paints
//! the preview of this rectangle and moves/zooms it; the final rendering happens
//! here, in Rust, on the original picture, never on the preview: JPEG 90, or PNG
//! when the picture has transparency (a JPEG would fill it).
use crate::i18n::t;
use anyhow::Result;
use image::{imageops::FilterType, RgbaImage};
use std::cell::Cell;

/// Side of the displayed crop area.
pub const VIEW: f32 = 260.;
/// Side of the final rendering: 256 is enough for a round avatar and stays
/// light.
pub const OUT: u32 = 256;
/// Frame of the profile banner on screen: 3:1, like its display.
pub const BANNER_VIEW: (f32, f32) = (450., 150.);
/// Largest width of the sent banner (1500×500): sharp on a dense screen,
/// without uploading a 4000 px photo for a strip.
pub const BANNER_OUT_WIDTH: u32 = 1500;
pub const MAX_ZOOM: f32 = 5.;
/// Largest side accepted for a picture.
pub const MAX_SIDE: u32 = 4096;
/// Largest side of the working copy: at `MAX_ZOOM`, the area only shows `VIEW /
/// MAX_ZOOM` source pixels, so 6× `VIEW` keeps all the useful detail without
/// running a Lanczos on 4000 px at each mouse move.
pub const WORKING_SIDE: u32 = (VIEW as u32) * 6;
/// Side of the preview texture: twice the area, so sharp at zoom 1 and up to
/// zoom 2 without ever reducing the working picture six times (the rendering
/// has no mipmaps: a 6 to 1 reduction shimmers).
pub const PREVIEW_TEX: u32 = (VIEW as u32) * 2;

/// Largest file offered to the cropping window.
const MAX_BYTES: u64 = 20 * 1024 * 1024;

/// Lets the user choose a picture: its name, then its bytes or why it is
/// refused. `None` when nothing was chosen.
pub async fn pick() -> Option<(String, std::result::Result<Vec<u8>, String>)> {
    let file = rfd::AsyncFileDialog::new()
        .add_filter(t("common.image"), &["png", "jpg", "jpeg", "webp"])
        .pick_file()
        .await?;
    let read = async {
        let size = tokio::fs::metadata(file.path()).await?.len();
        anyhow::ensure!(size <= MAX_BYTES, t("gpui.avatarTooLarge"));
        Ok::<_, anyhow::Error>(file.read().await)
    };
    Some((file.file_name(), read.await.map_err(|error| error.to_string())))
}

thread_local! {
    /// Number of CPU crops run since the start: the harness checks that a drag
    /// in the editor triggers none (the preview is a texture painted and moved
    /// by the layout, not a crop done again). Per thread: the editor crops on
    /// the thread of the interface, and the tests, each on its own, do not
    /// count each other.
    static CROPS: Cell<u32> = const { Cell::new(0) };
}

/// CPU crops already run (see `CROPS`).
#[cfg(any(debug_assertions, test))]
pub fn crops() -> u32 {
    CROPS.with(Cell::get)
}

/// What the cropped picture becomes. `round` only changes the preview: the
/// output stays a square JPEG (the circle is how the avatar is displayed, not
/// the file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Account,
    Space(String),
    Room(String),
    /// Logo of a space being created: the JPEG stays as a draft in the dialog
    /// instead of being uploaded (name of the original file).
    SpaceDraft(String),
    /// Banner of the profile (3:1).
    Banner,
}

impl Target {
    pub fn round(&self) -> bool {
        matches!(self, Self::Account)
    }

    /// Displayed frame, (width, height): square, or 3:1 for the banner.
    pub fn frame(&self) -> (f32, f32) {
        match self {
            Self::Banner => BANNER_VIEW,
            _ => (VIEW, VIEW),
        }
    }

    /// Size of the JPEG sent for this crop. An avatar or a logo is always
    /// 256×256; the banner keeps the detail of the chosen area, without
    /// enlarging it, up to 1500×500, and always exactly 3:1.
    pub fn output(&self, rect: CropRect) -> (u32, u32) {
        match self {
            Self::Banner => {
                let width = (rect.width.round() as u32).clamp(3, BANNER_OUT_WIDTH);
                let width = width - width % 3;
                (width, width / 3)
            }
            _ => (OUT, OUT),
        }
    }

    /// Key of the surface that opened the editor, for the check trace.
    #[cfg(debug_assertions)]
    pub fn key(&self) -> String {
        match self {
            Self::Account => "account".into(),
            Self::Space(id) => format!("space:{id}"),
            Self::Room(id) => format!("room:{id}"),
            Self::SpaceDraft(name) => format!("space-draft:{name}"),
            Self::Banner => "banner".into(),
        }
    }
}

/// Rectangle of the crop, in pixels of the source, with the proportions of the
/// frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Smallest scale at which the picture covers the whole `frame`: below it,
/// empty edges would appear in the round avatar or the strip.
pub fn base_scale(width: u32, height: u32, frame: (f32, f32)) -> f32 {
    if width == 0 || height == 0 {
        return 1.;
    }
    (frame.0 / width as f32).max(frame.1 / height as f32)
}

/// Smallest zoom: the whole picture fits in the frame. 1 when it already has
/// its proportions (no band possible), 1/3 for a square in the 3:1 strip.
pub fn min_zoom(width: u32, height: u32, frame: (f32, f32)) -> f32 {
    if width == 0 || height == 0 {
        return 1.;
    }
    let contain = (frame.0 / width as f32).min(frame.1 / height as f32);
    (contain / base_scale(width, height, frame)).min(1.)
}

fn bounded_zoom(zoom: f32, width: u32, height: u32, frame: (f32, f32)) -> f32 {
    zoom.clamp(min_zoom(width, height, frame), MAX_ZOOM)
}

/// Bounds the offset: a picture larger than the frame always covers it, a
/// smaller one (zoomed out) stays whole inside.
pub fn clamp_offset(
    offset: (f32, f32),
    width: u32,
    height: u32,
    zoom: f32,
    frame: (f32, f32),
) -> (f32, f32) {
    let scale = base_scale(width, height, frame) * bounded_zoom(zoom, width, height, frame);
    let max_x = (width as f32 * scale - frame.0).abs() / 2.;
    let max_y = (height as f32 * scale - frame.1).abs() / 2.;
    (
        offset.0.clamp(-max_x, max_x),
        offset.1.clamp(-max_y, max_y),
    )
}

/// Source rectangle visible in the frame, for a given zoom and offset: always
/// with the proportions of the frame (square, or 3:1).
pub fn crop_rect(
    width: u32,
    height: u32,
    zoom: f32,
    offset: (f32, f32),
    frame: (f32, f32),
) -> CropRect {
    if width == 0 || height == 0 {
        return CropRect {
            x: 0.,
            y: 0.,
            width: 0.,
            height: 0.,
        };
    }
    let zoom = bounded_zoom(zoom, width, height, frame);
    let scale = base_scale(width, height, frame) * zoom;
    let (w, h) = (width as f32, height as f32);
    // At zoom ≥ 1 the window stays in the picture (the floating point rounding
    // must not make it overflow by a thousandth of a pixel); zoomed out, it
    // overflows and `cropped` fills the bands.
    let fit = |window: f32, side: f32| if zoom >= 1. { window.min(side) } else { window };
    let crop_width = fit(frame.0 / scale, w).max(1.);
    let crop_height = fit(frame.1 / scale, h).max(1.);
    // The centre of the picture stays at the centre of the area; `offset` moves
    // the crop window the opposite way of the drag. Bounds: inside the picture
    // when the window is smaller, around it otherwise.
    let x = ((w - crop_width) / 2. - offset.0 / scale)
        .clamp((w - crop_width).min(0.), (w - crop_width).max(0.));
    let y = ((h - crop_height) / 2. - offset.1 / scale)
        .clamp((h - crop_height).min(0.), (h - crop_height).max(0.));
    CropRect {
        x,
        y,
        width: crop_width,
        height: crop_height,
    }
}

/// Decodes the chosen picture at the limit of an avatar (the tests of the
/// backend).
#[cfg(test)]
pub fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    decode_for(bytes, &Target::Account)
}

/// Like [`decode`], at the limit of the target: a strip often comes from a wide
/// photo (up to 8192 px on a side), but never from more pixels than an avatar
/// of `MAX_SIDE`².
pub fn decode_for(bytes: &[u8], target: &Target) -> Result<RgbaImage> {
    let (max_side, too_large) = match target {
        Target::Banner => (2 * MAX_SIDE, "gpui.imageTooLarge"),
        _ => (MAX_SIDE, "gpui.avatarTooLarge"),
    };
    let image = image::load_from_memory(bytes)
        .map_err(|_| anyhow::anyhow!(crate::i18n::t("gpui.unreadableImage")))?;
    let (width, height) = (image.width(), image.height());
    anyhow::ensure!(width > 0 && height > 0, crate::i18n::t("gpui.unreadableImage"));
    anyhow::ensure!(
        width <= max_side
            && height <= max_side
            && u64::from(width) * u64::from(height) <= u64::from(MAX_SIDE) * u64::from(MAX_SIDE),
        crate::i18n::t(too_large)
    );
    Ok(image.to_rgba8())
}

/// Reduced copy for the preview: the crop stays identical (same relative
/// scale), but the cut at each mouse move never reads 4000 px again.
pub fn working_copy(source: &RgbaImage) -> RgbaImage {
    reduce(source, WORKING_SIDE)
}

/// Proportional reduction whose largest side is at most `side`: the working
/// picture, then its preview texture, are built once at the opening. No CPU
/// crop happens during a drag.
pub fn reduce(source: &RgbaImage, side: u32) -> RgbaImage {
    let (width, height) = (source.width(), source.height());
    let largest = width.max(height);
    if largest <= side {
        return source.clone();
    }
    let ratio = side as f32 / largest as f32;
    let target_width = ((width as f32 * ratio).round() as u32).max(1);
    let target_height = ((height as f32 * ratio).round() as u32).max(1);
    image::imageops::resize(source, target_width, target_height, FilterType::Triangle)
}

/// Does the picture have transparent pixels? The rendering then keeps them:
/// PNG, transparent bands, instead of a JPEG that would put black behind.
pub fn has_transparency(source: &RgbaImage) -> bool {
    source.pixels().any(|pixel| pixel.0[3] < 255)
}

/// Background of the rendering: transparent when the picture is, otherwise the
/// colour of its edges, which fills the bands of a zoom out.
pub fn background(source: &RgbaImage) -> image::Rgba<u8> {
    if has_transparency(source) {
        image::Rgba([0, 0, 0, 0])
    } else {
        edge_color(source)
    }
}

/// Colour of the bands of an opaque picture zoomed out: the average of its
/// edges (weighted by the opacity) extends a plain background (logo on a
/// background) without a visible line. All edges transparent: black.
pub fn edge_color(source: &RgbaImage) -> image::Rgba<u8> {
    let (width, height) = source.dimensions();
    let mut sum = [0u64; 3];
    let mut weight = 0u64;
    let mut add = |x: u32, y: u32| {
        let pixel = source.get_pixel(x, y).0;
        let alpha = u64::from(pixel[3]);
        for (total, value) in sum.iter_mut().zip(pixel) {
            *total += u64::from(value) * alpha;
        }
        weight += alpha;
    };
    if width > 0 && height > 0 {
        for x in 0..width {
            add(x, 0);
            if height > 1 {
                add(x, height - 1);
            }
        }
        for y in 1..height.saturating_sub(1) {
            add(0, y);
            if width > 1 {
                add(width - 1, y);
            }
        }
    }
    if weight < 255 {
        return image::Rgba([0, 0, 0, 255]);
    }
    let channel = |total: u64| (total / weight).min(255) as u8;
    image::Rgba([channel(sum[0]), channel(sum[1]), channel(sum[2]), 255])
}

/// Cropped area, resized to `out` (width, height), laid on [`background`]: the
/// bands of a zoom out take the colour of the edges, or stay transparent when
/// the picture is.
pub fn cropped(source: &RgbaImage, rect: CropRect, out: (u32, u32), filter: FilterType) -> RgbaImage {
    CROPS.with(|crops| crops.set(crops.get() + 1));
    let out = (out.0.max(1), out.1.max(1));
    let mut canvas = RgbaImage::from_pixel(out.0, out.1, background(source));
    let (width, height) = source.dimensions();
    if width == 0 || height == 0 || rect.width <= 0. || rect.height <= 0. {
        return canvas;
    }
    let scale_x = out.0 as f32 / rect.width;
    let scale_y = out.1 as f32 / rect.height;
    // Part of the picture visible in the window: the whole window at zoom ≥ 1,
    // all or nearly all of the picture when zoomed out.
    let left = rect.x.max(0.);
    let top = rect.y.max(0.);
    let right = (rect.x + rect.width).min(width as f32);
    let bottom = (rect.y + rect.height).min(height as f32);
    let x = (left.round() as u32).min(width - 1);
    let y = (top.round() as u32).min(height - 1);
    let crop_width = (right.round() as u32).min(width).saturating_sub(x).max(1);
    let crop_height = (bottom.round() as u32).min(height).saturating_sub(y).max(1);
    let dest_x = ((left - rect.x) * scale_x).round() as i64;
    let dest_y = ((top - rect.y) * scale_y).round() as i64;
    let dest_width = (((right - left) * scale_x).round() as u32).clamp(1, out.0);
    let dest_height = (((bottom - top) * scale_y).round() as u32).clamp(1, out.1);
    let crop = image::imageops::crop_imm(source, x, y, crop_width, crop_height).to_image();
    let placed = if (crop_width, crop_height) == (dest_width, dest_height) {
        crop
    } else {
        image::imageops::resize(&crop, dest_width, dest_height, filter)
    };
    image::imageops::overlay(&mut canvas, &placed, dest_x, dest_y);
    canvas
}

/// JPEG quality 90.
pub fn jpeg(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(image)?;
    Ok(bytes)
}

/// Lossless PNG, for a picture that keeps its transparency.
pub fn png(image: &RgbaImage) -> Result<Vec<u8>> {
    use image::ImageEncoder as _;
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut bytes,
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(image.as_raw(), image.width(), image.height(), image::ExtendedColorType::Rgba8)?;
    Ok(bytes)
}

/// Final crop: the original picture at the output resolution, then JPEG, or PNG
/// when it has transparency (see [`mime`] for the sending).
pub fn final_image(source: &RgbaImage, rect: CropRect, out: (u32, u32)) -> Result<Vec<u8>> {
    let image = cropped(source, rect, out, FilterType::Lanczos3);
    if has_transparency(source) {
        png(&image)
    } else {
        jpeg(&image)
    }
}

/// MIME type of a rendering of [`final_image`], from its signature: the sending
/// actions still carry the name `jpeg`, but a transparent logo arrives there as
/// PNG.
pub fn mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else {
        "image/jpeg"
    }
}

/// Deterministic preview picture of the harness: four plain quadrants, so that
/// a capture shows the zoom, the offset and the crop without a network.
#[cfg(any(debug_assertions, test))]
pub fn fixture(width: u32, height: u32) -> RgbaImage {
    let mut image = RgbaImage::from_pixel(width, height, image::Rgba([32, 36, 44, 255]));
    let colors = [
        image::Rgba([214, 88, 74, 255]),
        image::Rgba([74, 168, 214, 255]),
        image::Rgba([232, 196, 92, 255]),
        image::Rgba([104, 190, 128, 255]),
    ];
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let quadrant = (if x >= width / 2 { 1 } else { 0 }) + (if y >= height / 2 { 2 } else { 0 });
        *pixel = colors[quadrant as usize];
    }
    // A white square exactly at the centre of the picture: a centred crop keeps
    // this mark at the centre of the output, an offset moves it out.
    let marker = (width.min(height) / 20).max(6);
    let left = width / 2 - marker / 2;
    let top = height / 2 - marker / 2;
    for y in top..(top + marker).min(height) {
        for x in left..(left + marker).min(width) {
            image.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::{base_scale, clamp_offset, crop_rect, cropped, min_zoom, Target, MAX_ZOOM, VIEW};
    use image::imageops::FilterType;

    /// Square frame of the avatars and logos.
    const CARRE: (f32, f32) = (VIEW, VIEW);

    #[test]
    fn le_cadrage_couvre_toute_la_zone_et_reste_centre() {
        // Landscape 1200×800: at zoom 1, the square takes the height and is
        // centred.
        let rect = crop_rect(1200, 800, 1., (0., 0.), CARRE);
        assert!((rect.width - 800.).abs() < 0.01, "{rect:?}");
        assert!((rect.x - 200.).abs() < 0.01, "{rect:?}");
        assert!((rect.y - 0.).abs() < 0.01, "{rect:?}");
        // Portrait 800×1200: symmetrical.
        let rect = crop_rect(800, 1200, 1., (0., 0.), CARRE);
        assert!((rect.width - 800.).abs() < 0.01, "{rect:?}");
        assert!((rect.x - 0.).abs() < 0.01, "{rect:?}");
        assert!((rect.y - 200.).abs() < 0.01, "{rect:?}");
        // Zoom 2: the square is twice as small, still at the centre.
        let rect = crop_rect(1200, 800, 2., (0., 0.), CARRE);
        assert!((rect.width - 400.).abs() < 0.01, "{rect:?}");
        assert!((rect.x - 400.).abs() < 0.01, "{rect:?}");
        assert!((rect.y - 200.).abs() < 0.01, "{rect:?}");
        // The zoom is limited to MAX_ZOOM: beyond it, the crop no longer
        // changes.
        assert_eq!(
            crop_rect(1200, 800, 9., (0., 0.), CARRE),
            crop_rect(1200, 800, MAX_ZOOM, (0., 0.), CARRE)
        );
        // And zoomed out as far as possible, the whole picture fits in the
        // square.
        assert_eq!(
            crop_rect(1200, 800, 0.2, (0., 0.), CARRE),
            crop_rect(1200, 800, min_zoom(1200, 800, CARRE), (0., 0.), CARRE)
        );
    }

    #[test]
    fn le_deplacement_est_borne_et_amene_le_bord_de_l_image() {
        // Zoom 1.2 on 1200×800: 468 px wide on screen, so 104 px of margin on
        // each side: a drag of 1000 px stops there.
        let (x, y) = clamp_offset((1000., 1000.), 1200, 800, 1.2, CARRE);
        assert!((x - 104.).abs() < 0.01, "{x}");
        assert!((y - 26.).abs() < 0.01, "{y}");
        // At the right bound, the crop window touches the left edge.
        let rect = crop_rect(1200, 800, 1.2, (x, y), CARRE);
        assert!((rect.x - 0.).abs() < 0.01, "{rect:?}");
        // Same bound on the left: the right edge of the picture.
        let rect = crop_rect(1200, 800, 1.2, (-x, 0.), CARRE);
        assert!((rect.x + rect.width - 1200.).abs() < 0.01, "{rect:?}");
        // An offset out of bounds is brought back before it is applied.
        let clamped = clamp_offset((5., -5.), 1200, 800, 1., CARRE);
        let rect = crop_rect(1200, 800, 1., clamped, CARRE);
        assert!((rect.x - 184.62).abs() < 0.05, "{rect:?}");
    }

    #[test]
    fn la_copie_de_travail_garde_le_meme_cadrage_relatif() {
        // A copy reduced by half gives the same relative rectangle: this is
        // what allows the fast preview without changing the final crop.
        let full = base_scale(1200, 800, CARRE);
        let half = base_scale(600, 400, CARRE);
        assert!((half - full * 2.).abs() < 1e-4, "{full} {half}");
        let full_rect = crop_rect(1200, 800, 1.7, (30., -12.), CARRE);
        let half_rect = crop_rect(600, 400, 1.7, (30., -12.), CARRE);
        assert!((full_rect.x / 2. - half_rect.x).abs() < 0.01);
        assert!((full_rect.y / 2. - half_rect.y).abs() < 0.01);
        assert!((full_rect.width / 2. - half_rect.width).abs() < 0.01);
    }

    #[test]
    fn le_rendu_de_sortie_est_un_carre_de_la_taille_demandee() {
        let source = super::fixture(1200, 800);
        let rect = crop_rect(1200, 800, 1., (0., 0.), CARRE);
        let out = cropped(&source, rect, (256, 256), FilterType::Lanczos3);
        assert_eq!(out.dimensions(), (256, 256));
        // The white mark is at the centre of the picture: a centred crop keeps
        // it at the centre of the output.
        let centre = out.get_pixel(128, 128);
        assert!(
            centre.0[0] > 230 && centre.0[1] > 230 && centre.0[2] > 230,
            "cadrage décentré : {centre:?}"
        );
        // Moved to the bound, the mark leaves the frame.
        let offset = super::clamp_offset((1e6, 0.), 1200, 800, 1., CARRE);
        let panned = cropped(
            &source,
            crop_rect(1200, 800, 1., offset, CARRE),
            (256, 256),
            FilterType::Triangle,
        );
        let centre = panned.get_pixel(128, 128);
        assert!(
            !(centre.0[0] > 230 && centre.0[1] > 230 && centre.0[2] > 230),
            "le déplacement n'a pas décalé le cadrage : {centre:?}"
        );
        // The JPEG output has no transparency: the round mask of the preview is
        // painted by the interface, not cut here.
        let jpeg = super::final_image(&source, rect, (256, 256)).expect("jpeg");
        assert_eq!(super::mime(&jpeg), "image/jpeg", "image opaque : JPEG");
        assert_eq!(&jpeg[0..2], &[0xff, 0xd8], "en-tête JPEG attendu");
        assert!(jpeg.len() > 1000, "JPEG vide : {}", jpeg.len());
    }

    #[test]
    fn seules_les_decoupes_comptent_comme_reconstructions() {
        // Opening the editor only reduces copies (no crop); a drag must not
        // crop anything at all, and the confirmation exactly once.
        let source = super::fixture(1200, 800);
        let before = super::crops();
        let working = super::reduce(&source, super::PREVIEW_TEX);
        assert_eq!(working.dimensions(), (520, 347));
        let light = super::reduce(&working, super::PREVIEW_TEX);
        assert_eq!(light.dimensions(), working.dimensions());
        assert_eq!(super::crops(), before, "réduire n'est pas découper");
        let _ = cropped(&source, crop_rect(1200, 800, 1., (0., 0.), CARRE), (256, 256), FilterType::Triangle);
        assert_eq!(super::crops(), before + 1, "une découpe doit être comptée");
    }

    #[test]
    fn le_plafond_de_zoom_ne_deborde_jamais_la_source() {
        for zoom in [1., 2.5, MAX_ZOOM] {
            let rect = crop_rect(1200, 800, zoom, (1e6, -1e6), CARRE);
            assert!(rect.x >= 0. && rect.y >= 0.);
            assert!(rect.x + rect.width <= 1200.01);
            assert!(rect.y + rect.height <= 800.01);
            assert!((rect.width * base_scale(1200, 800, CARRE) * zoom - VIEW).abs() < 0.01);
        }
    }

    #[test]
    fn la_banniere_se_cadre_en_3_1_et_sort_sans_agrandir() {
        let cadre = Target::Banner.frame();
        assert_eq!(cadre.0 / cadre.1, 3.);
        // 1600×1200 photo: at zoom 1, the strip takes the whole width and is
        // centred vertically.
        let rect = crop_rect(1600, 1200, 1., (0., 0.), cadre);
        assert!((rect.width - 1600.).abs() < 0.01, "{rect:?}");
        assert!((rect.height - 533.33).abs() < 0.01, "{rect:?}");
        assert!((rect.y - 333.33).abs() < 0.01, "{rect:?}");
        // Dragging down to the bound shows the top of the photo; at zoom 1, no
        // play in width.
        let offset = clamp_offset((1e6, 1e6), 1600, 1200, 1., cadre);
        assert!(offset.0.abs() < 0.01, "{offset:?}");
        assert!(crop_rect(1600, 1200, 1., offset, cadre).y.abs() < 0.01);
        // Picture already wider than 3:1: the strip takes the height.
        let large = crop_rect(4000, 1000, 1., (0., 0.), cadre);
        assert!((large.width - 3000.).abs() < 0.01, "{large:?}");
        assert!((large.height - 1000.).abs() < 0.01, "{large:?}");
        // Output: 1500×500 at most, never enlarged, always exactly 3:1.
        assert_eq!(Target::Banner.output(large), (1500, 500));
        assert_eq!(Target::Banner.output(crop_rect(1000, 600, 1., (0., 0.), cadre)), (999, 333));
        assert_eq!(Target::Account.output(large), (256, 256));
        let source = super::fixture(1600, 1200);
        let jpeg = super::final_image(&source, rect, Target::Banner.output(rect)).unwrap();
        let image = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((image.width(), image.height()), (1500, 500));
    }

    #[test]
    fn on_peut_dezoomer_jusqu_a_voir_toute_l_image_avec_des_bandes() {
        let cadre = Target::Banner.frame();
        // Square logo in the 3:1 strip: at the furthest, 33 %, the whole height
        // fits and bands are added on the left and right.
        let zoom = min_zoom(900, 900, cadre);
        assert!((zoom - 1. / 3.).abs() < 1e-4, "{zoom}");
        assert_eq!(min_zoom(1500, 500, cadre), 1., "déjà en 3:1 : rien à dézoomer");
        let rect = crop_rect(900, 900, 0.01, (0., 0.), cadre);
        assert!((rect.height - 900.).abs() < 0.01 && (rect.width - 2700.).abs() < 0.01, "{rect:?}");
        assert!((rect.x + 900.).abs() < 0.01 && rect.y.abs() < 0.01, "{rect:?}");
        // Zoomed out, the logo moves in the strip without leaving it.
        let offset = clamp_offset((1e6, 1e6), 900, 900, zoom, cadre);
        assert!((offset.0 - 150.).abs() < 0.01 && offset.1.abs() < 0.01, "{offset:?}");
        let collé = crop_rect(900, 900, zoom, offset, cadre);
        assert!((collé.x + 1800.).abs() < 0.01, "logo collé à droite : {collé:?}");
        // The rendering: bands of the colour of the edges, logo intact in the
        // middle.
        let mut logo = image::RgbaImage::from_pixel(900, 900, image::Rgba([60, 62, 66, 255]));
        for y in 300..600 {
            for x in 300..600 {
                logo.put_pixel(x, y, image::Rgba([250, 210, 20, 255]));
            }
        }
        assert_eq!(super::edge_color(&logo), image::Rgba([60, 62, 66, 255]));
        let out = Target::Banner.output(rect);
        assert_eq!(out, (1500, 500));
        let rendu = cropped(&logo, rect, out, FilterType::Triangle);
        for x in [2, 200, 1300, 1497] {
            assert_eq!(rendu.get_pixel(x, 250), &image::Rgba([60, 62, 66, 255]), "bande à x={x}");
        }
        assert_eq!(rendu.get_pixel(750, 250), &image::Rgba([250, 210, 20, 255]), "logo au centre");
        assert_eq!(super::edge_color(&image::RgbaImage::new(4, 4)), image::Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn une_image_transparente_garde_sa_transparence_en_png() {
        let cadre = Target::Banner.frame();
        // Yellow logo on a transparent background, zoomed out as far as
        // possible: the background and the bands stay transparent, the logo
        // opaque.
        let mut logo = image::RgbaImage::from_pixel(900, 900, image::Rgba([0, 0, 0, 0]));
        for y in 300..600 {
            for x in 300..600 {
                logo.put_pixel(x, y, image::Rgba([250, 210, 20, 255]));
            }
        }
        assert!(super::has_transparency(&logo));
        let rect = crop_rect(900, 900, 0.01, (0., 0.), cadre);
        let out = Target::Banner.output(rect);
        let bytes = super::final_image(&logo, rect, out).unwrap();
        assert_eq!(super::mime(&bytes), "image/png");
        let rendu = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(rendu.dimensions(), (1500, 500));
        assert_eq!(rendu.get_pixel(100, 250).0[3], 0, "bande transparente");
        assert_eq!(rendu.get_pixel(520, 250).0[3], 0, "fond du logo transparent");
        assert_eq!(rendu.get_pixel(750, 250), &image::Rgba([250, 210, 20, 255]), "logo intact");
        // An opaque picture stays a JPEG, with bands of the colour of the
        // edges.
        assert!(!super::has_transparency(&super::fixture(40, 40)));
    }
}
