//! Recadrage d'une image choisie — port de `src/components/chat/ImageCropper.tsx`.
//!
//! La géométrie est pure et testée sans interface. Au zoom 1, l'image couvre
//! juste le cadre ; on peut dézoomer jusqu'à la voir en entier (bandes de la
//! couleur de ses bords autour) et zoomer jusqu'à `MAX_ZOOM`. Le déplacement
//! est borné aux bords, et le rectangle final est exprimé dans les
//! coordonnées de la source (il déborde de l'image quand on a dézoomé).
//! Le cadre est carré pour un avatar ou un logo, en 3:1 pour la bannière de
//! profil. L'interface ne fait que peindre l'aperçu de ce rectangle et
//! déplacer/zoomer celui-ci ; le rendu final se fait ici, en Rust, sur
//! l'image d'origine — jamais sur l'aperçu : JPEG 90, ou PNG quand l'image a
//! de la transparence (un JPEG la remplirait).
use anyhow::Result;
use image::{imageops::FilterType, RgbaImage};
use std::cell::Cell;

/// Côté de la zone de recadrage affichée, comme `VIEW` dans le composant React.
pub const VIEW: f32 = 260.;
/// Côté du rendu final : 256 suffit pour un médaillon et reste léger.
pub const OUT: u32 = 256;
/// Cadre de la bannière de profil à l'écran : 3:1, comme son affichage.
pub const BANNER_VIEW: (f32, f32) = (450., 150.);
/// Largeur maximale de la bannière envoyée (1500×500) : nette sur un écran
/// dense, sans téléverser une photo de 4000 px pour un bandeau.
pub const BANNER_OUT_WIDTH: u32 = 1500;
pub const MAX_ZOOM: f32 = 5.;
/// Même plafond que l'ancien recadrage automatique du compte.
pub const MAX_SIDE: u32 = 4096;
/// Côté maximal de la copie de travail : à `MAX_ZOOM`, la zone ne montre plus
/// que `VIEW / MAX_ZOOM` pixels source, donc 6× `VIEW` garde toute la finesse
/// utile sans refaire un Lanczos sur 4000 px à chaque mouvement de souris.
pub const WORKING_SIDE: u32 = (VIEW as u32) * 6;
/// Côté de la texture d'aperçu : deux fois la zone, donc nette à zoom 1 et
/// jusqu'à zoom 2 sans jamais réduire l'image de travail d'un facteur six (le
/// rendu n'a pas de mipmaps : une réduction de 6 pour 1 scintille).
pub const PREVIEW_TEX: u32 = (VIEW as u32) * 2;

thread_local! {
    /// Nombre de découpes CPU exécutées depuis le démarrage : le harnais
    /// vérifie qu'un glisser dans l'éditeur n'en déclenche aucune (l'aperçu
    /// est une texture peinte et déplacée par la mise en page, pas un
    /// recadrage refait). Par fil : l'éditeur découpe sur le fil de
    /// l'interface, et les tests, chacun sur le sien, ne se comptent pas
    /// entre eux.
    static CROPS: Cell<u32> = const { Cell::new(0) };
}

/// Découpes CPU déjà exécutées (voir `CROPS`).
#[cfg(any(debug_assertions, test))]
pub fn crops() -> u32 {
    CROPS.with(Cell::get)
}

/// Ce que l'image recadrée devient. `round` ne change que l'aperçu : la sortie
/// reste un carré JPEG, comme dans Tauri où le canvas produit toujours un
/// carré (le cercle est l'affichage de l'avatar, pas le fichier).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Account,
    Space(String),
    Room(String),
    /// Logo d'un Espace en cours de création : le JPEG reste en brouillon
    /// dans la modale au lieu d'être téléversé (nom du fichier d'origine).
    SpaceDraft(String),
    /// Bannière du profil (3:1).
    Banner,
}

impl Target {
    pub fn round(&self) -> bool {
        matches!(self, Self::Account)
    }

    /// Cadre affiché, (largeur, hauteur) : carré, ou 3:1 pour la bannière.
    pub fn frame(&self) -> (f32, f32) {
        match self {
            Self::Banner => BANNER_VIEW,
            _ => (VIEW, VIEW),
        }
    }

    /// Taille du JPEG envoyé pour ce cadrage. Un avatar ou un logo fait
    /// toujours 256×256 ; la bannière garde la finesse de la zone choisie,
    /// sans l'agrandir, jusqu'à 1500×500, et toujours en 3:1 exact.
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

    /// Clé de la surface qui a ouvert l'éditeur, pour la trace de vérification.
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

/// Rectangle du cadrage, en pixels de la source, aux proportions du cadre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Échelle minimale pour que l'image couvre tout le cadre `frame` : en
/// dessous, des bords vides apparaîtraient dans le médaillon ou le bandeau.
pub fn base_scale(width: u32, height: u32, frame: (f32, f32)) -> f32 {
    if width == 0 || height == 0 {
        return 1.;
    }
    (frame.0 / width as f32).max(frame.1 / height as f32)
}

/// Zoom minimal : l'image entière tient dans le cadre. 1 si elle a déjà ses
/// proportions (aucune bande possible), 1/3 pour un carré dans le bandeau 3:1.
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

/// Borne le déplacement : une image plus grande que le cadre le couvre
/// toujours, une image plus petite (dézoomée) reste entière dedans.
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

/// Rectangle source visible dans le cadre, pour un zoom et un déplacement
/// donnés : toujours aux proportions du cadre (carré, ou 3:1).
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
    // Au zoom ≥ 1 la fenêtre reste dans l'image (l'arrondi flottant ne doit
    // pas la faire déborder d'un millième de pixel) ; dézoomée, elle déborde
    // et `cropped` remplit les bandes.
    let fit = |window: f32, side: f32| if zoom >= 1. { window.min(side) } else { window };
    let crop_width = fit(frame.0 / scale, w).max(1.);
    let crop_height = fit(frame.1 / scale, h).max(1.);
    // Le centre de l'image reste au centre de la zone ; `offset` déplace la
    // fenêtre de cadrage dans le sens inverse du glissement. Bornes : dans
    // l'image si la fenêtre est plus petite, autour d'elle sinon.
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

/// Décode l'image choisie au plafond d'un avatar (les tests du backend).
#[cfg(test)]
pub fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    decode_for(bytes, &Target::Account)
}

/// Comme [`decode`], au plafond de la cible : un bandeau part souvent d'une
/// photo large (jusqu'à 8192 px de côté), mais jamais de plus de pixels
/// qu'un avatar de `MAX_SIDE`².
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

/// Copie réduite pour l'aperçu : le cadrage reste identique (même échelle
/// relative), mais la découpe par mouvement de souris ne relit jamais 4000 px.
pub fn working_copy(source: &RgbaImage) -> RgbaImage {
    reduce(source, WORKING_SIDE)
}

/// Réduction proportionnelle dont le plus grand côté vaut au plus `side` :
/// l'image de travail, puis sa texture d'aperçu, sont construites une fois à
/// l'ouverture. Aucun recadrage CPU n'a lieu pendant un glisser.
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

/// L'image a-t-elle des pixels transparents ? Alors le rendu la garde : PNG,
/// bandes transparentes, au lieu d'un JPEG qui mettrait du noir derrière.
pub fn has_transparency(source: &RgbaImage) -> bool {
    source.pixels().any(|pixel| pixel.0[3] < 255)
}

/// Fond du rendu : transparent si l'image l'est, sinon la couleur de ses
/// bords, qui remplit les bandes d'un dézoom.
pub fn background(source: &RgbaImage) -> image::Rgba<u8> {
    if has_transparency(source) {
        image::Rgba([0, 0, 0, 0])
    } else {
        edge_color(source)
    }
}

/// Couleur des bandes d'une image opaque dézoomée : la moyenne de ses bords
/// (pondérée par l'opacité) prolonge un fond uni (logo sur fond) sans trait
/// visible. Bords tout transparents : noir.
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

/// Zone recadrée, redimensionnée à `out` (largeur, hauteur), posée sur
/// [`background`] : les bandes d'un dézoom prennent la couleur des bords, ou
/// restent transparentes si l'image l'est.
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
    // Partie de l'image visible dans la fenêtre : toute la fenêtre au zoom
    // ≥ 1, l'image entière ou presque quand on a dézoomé.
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

/// JPEG qualité 90, comme `canvas.toBlob(..., "image/jpeg", 0.9)`.
pub fn jpeg(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(image)?;
    Ok(bytes)
}

/// PNG sans perte, pour une image qui garde sa transparence.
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

/// Recadrage final : l'image d'origine à la résolution de sortie, puis JPEG,
/// ou PNG si elle a de la transparence (voir [`mime`] pour l'envoi).
pub fn final_image(source: &RgbaImage, rect: CropRect, out: (u32, u32)) -> Result<Vec<u8>> {
    let image = cropped(source, rect, out, FilterType::Lanczos3);
    if has_transparency(source) {
        png(&image)
    } else {
        jpeg(&image)
    }
}

/// Type MIME d'un rendu de [`final_image`], d'après sa signature : les
/// actions d'envoi portent encore le nom `jpeg`, mais un logo transparent y
/// arrive en PNG.
pub fn mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else {
        "image/jpeg"
    }
}

/// Image d'aperçu déterministe du harnais : quatre quadrants francs, pour
/// qu'une capture montre le zoom, le déplacement et le cadrage sans réseau.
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
    // Un carré blanc pile au centre de l'image : un cadrage centré garde ce
    // repère au centre de la sortie, un déplacement le fait sortir.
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

    /// Cadre carré des avatars et logos.
    const CARRE: (f32, f32) = (VIEW, VIEW);

    #[test]
    fn le_cadrage_couvre_toute_la_zone_et_reste_centre() {
        // Paysage 1200×800 : au zoom 1, le carré fait la hauteur et se centre.
        let rect = crop_rect(1200, 800, 1., (0., 0.), CARRE);
        assert!((rect.width - 800.).abs() < 0.01, "{rect:?}");
        assert!((rect.x - 200.).abs() < 0.01, "{rect:?}");
        assert!((rect.y - 0.).abs() < 0.01, "{rect:?}");
        // Portrait 800×1200 : symétrique.
        let rect = crop_rect(800, 1200, 1., (0., 0.), CARRE);
        assert!((rect.width - 800.).abs() < 0.01, "{rect:?}");
        assert!((rect.x - 0.).abs() < 0.01, "{rect:?}");
        assert!((rect.y - 200.).abs() < 0.01, "{rect:?}");
        // Zoom 2 : le carré est deux fois plus petit, toujours au centre.
        let rect = crop_rect(1200, 800, 2., (0., 0.), CARRE);
        assert!((rect.width - 400.).abs() < 0.01, "{rect:?}");
        assert!((rect.x - 400.).abs() < 0.01, "{rect:?}");
        assert!((rect.y - 200.).abs() < 0.01, "{rect:?}");
        // Le zoom est borné à MAX_ZOOM : au-delà, le cadrage ne change plus.
        assert_eq!(
            crop_rect(1200, 800, 9., (0., 0.), CARRE),
            crop_rect(1200, 800, MAX_ZOOM, (0., 0.), CARRE)
        );
        // Et dézoomé au plus loin, l'image entière tient dans le carré.
        assert_eq!(
            crop_rect(1200, 800, 0.2, (0., 0.), CARRE),
            crop_rect(1200, 800, min_zoom(1200, 800, CARRE), (0., 0.), CARRE)
        );
    }

    #[test]
    fn le_deplacement_est_borne_et_amene_le_bord_de_l_image() {
        // Zoom 1.2 sur 1200×800 : 468 px de large à l'écran, donc 104 px de
        // marge de chaque côté — un glissement de 1000 px s'arrête là.
        let (x, y) = clamp_offset((1000., 1000.), 1200, 800, 1.2, CARRE);
        assert!((x - 104.).abs() < 0.01, "{x}");
        assert!((y - 26.).abs() < 0.01, "{y}");
        // À la borne droite, la fenêtre de cadrage touche le bord gauche.
        let rect = crop_rect(1200, 800, 1.2, (x, y), CARRE);
        assert!((rect.x - 0.).abs() < 0.01, "{rect:?}");
        // Même borne à gauche : le bord droit de l'image.
        let rect = crop_rect(1200, 800, 1.2, (-x, 0.), CARRE);
        assert!((rect.x + rect.width - 1200.).abs() < 0.01, "{rect:?}");
        // Un déplacement hors bornes est ramené avant d'être appliqué.
        let clamped = clamp_offset((5., -5.), 1200, 800, 1., CARRE);
        let rect = crop_rect(1200, 800, 1., clamped, CARRE);
        assert!((rect.x - 184.62).abs() < 0.05, "{rect:?}");
    }

    #[test]
    fn la_copie_de_travail_garde_le_meme_cadrage_relatif() {
        // Une copie réduite de moitié donne le même rectangle relatif : c'est
        // ce qui autorise l'aperçu rapide sans changer le cadrage final.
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
        // Le repère blanc est au centre de l'image : un cadrage centré le
        // garde au centre de la sortie.
        let centre = out.get_pixel(128, 128);
        assert!(
            centre.0[0] > 230 && centre.0[1] > 230 && centre.0[2] > 230,
            "cadrage décentré : {centre:?}"
        );
        // Déplacé à la borne, le repère sort du cadre.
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
        // La sortie JPEG n'a pas de transparence : le masque rond de l'aperçu
        // est peint par l'interface, pas découpé ici.
        let jpeg = super::final_image(&source, rect, (256, 256)).expect("jpeg");
        assert_eq!(super::mime(&jpeg), "image/jpeg", "image opaque : JPEG");
        assert_eq!(&jpeg[0..2], &[0xff, 0xd8], "en-tête JPEG attendu");
        assert!(jpeg.len() > 1000, "JPEG vide : {}", jpeg.len());
    }

    #[test]
    fn seules_les_decoupes_comptent_comme_reconstructions() {
        // L'ouverture de l'éditeur ne réduit que des copies (aucune découpe) ;
        // un glisser ne doit plus rien découper du tout, et la confirmation
        // exactement une fois.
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
        // Photo 1600×1200 : au zoom 1, le bandeau prend toute la largeur et
        // se centre en hauteur.
        let rect = crop_rect(1600, 1200, 1., (0., 0.), cadre);
        assert!((rect.width - 1600.).abs() < 0.01, "{rect:?}");
        assert!((rect.height - 533.33).abs() < 0.01, "{rect:?}");
        assert!((rect.y - 333.33).abs() < 0.01, "{rect:?}");
        // Glisser vers le bas jusqu'à la borne montre le haut de la photo ;
        // à zoom 1, aucun jeu en largeur.
        let offset = clamp_offset((1e6, 1e6), 1600, 1200, 1., cadre);
        assert!(offset.0.abs() < 0.01, "{offset:?}");
        assert!(crop_rect(1600, 1200, 1., offset, cadre).y.abs() < 0.01);
        // Image déjà plus large que 3:1 : le bandeau prend la hauteur.
        let large = crop_rect(4000, 1000, 1., (0., 0.), cadre);
        assert!((large.width - 3000.).abs() < 0.01, "{large:?}");
        assert!((large.height - 1000.).abs() < 0.01, "{large:?}");
        // Sortie : 1500×500 au plus, jamais agrandie, toujours 3:1 exact.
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
        // Logo carré dans le bandeau 3:1 : au plus loin, 33 %, toute la
        // hauteur tient et des bandes s'ajoutent à gauche et à droite.
        let zoom = min_zoom(900, 900, cadre);
        assert!((zoom - 1. / 3.).abs() < 1e-4, "{zoom}");
        assert_eq!(min_zoom(1500, 500, cadre), 1., "déjà en 3:1 : rien à dézoomer");
        let rect = crop_rect(900, 900, 0.01, (0., 0.), cadre);
        assert!((rect.height - 900.).abs() < 0.01 && (rect.width - 2700.).abs() < 0.01, "{rect:?}");
        assert!((rect.x + 900.).abs() < 0.01 && rect.y.abs() < 0.01, "{rect:?}");
        // Dézoomé, le logo se déplace dans le bandeau sans en sortir.
        let offset = clamp_offset((1e6, 1e6), 900, 900, zoom, cadre);
        assert!((offset.0 - 150.).abs() < 0.01 && offset.1.abs() < 0.01, "{offset:?}");
        let collé = crop_rect(900, 900, zoom, offset, cadre);
        assert!((collé.x + 1800.).abs() < 0.01, "logo collé à droite : {collé:?}");
        // Le rendu : bandes de la couleur des bords, logo intact au milieu.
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
        // Logo jaune sur fond transparent, dézoomé au plus loin : le fond et
        // les bandes restent transparents, le logo opaque.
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
        // Une image opaque reste en JPEG, bandes de la couleur des bords.
        assert!(!super::has_transparency(&super::fixture(40, 40)));
    }
}
