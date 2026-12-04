//! Éditeur de recadrage d'image — port de `src/components/chat/ImageCropper.tsx`.
//!
//! Ouvert depuis le panneau Compte (avatar, bannière en 3:1), la fenêtre
//! « Gérer l'Espace » (logo) et les paramètres d'un salon (logo). La modale est peinte à la racine
//! de la fenêtre, par-dessus la surface qui l'a ouverte — dans Tauri le
//! recadreur s'ouvre depuis une boîte modale et doit passer devant elle.
//!
//! Le cadrage, le zoom et le déplacement sont calculés par `crate::image_crop`
//! (fonctions pures, testées) ; ce module ne peint que l'aperçu et déclenche
//! l'envoi du JPEG recadré.
use super::*;
use crate::image_crop::{self, Target};

/// Zoom à partir duquel l'aperçu utilise l'image de travail pleine résolution :
/// en dessous, la texture réduite à `PREVIEW_TEX` suffit et reste nette.
const DETAIL_ZOOM: f32 = 2.;

pub(super) struct CropSession {
    pub(super) target: Target,
    /// Image d'origine : c'est elle qui produit le JPEG final.
    pub(super) source: image::RgbaImage,
    /// Taille logique de l'image de travail : les deux textures la partagent,
    /// donc la géométrie ne saute pas quand l'aperçu change de résolution.
    size: (u32, u32),
    /// Image de travail (≤ 1560 px) : texture affichée à partir du zoom 2.
    detail: Arc<RenderImage>,
    /// Même image réduite à `PREVIEW_TEX` : texture du zoom 1.
    light: Arc<RenderImage>,
    pub(super) zoom: f32,
    pub(super) offset: (f32, f32),
    /// Fond du cadre quand on dézoome : la couleur des bords que
    /// `image_crop::cropped` met dans les bandes du JPEG, ou `None` pour une
    /// image transparente (le rendu PNG garde des bandes transparentes, le
    /// cadre montre alors le fond du panneau).
    fill: Option<Hsla>,
    drag: Option<CropDrag>,
    /// Découpes CPU déjà exécutées à l'ouverture : le harnais vérifie qu'un
    /// glisser n'en ajoute aucune (aucun recadrage n'est refait en direct).
    #[cfg(debug_assertions)]
    pub(super) crops_at_open: u32,
}

struct CropDrag {
    start: Point<Pixels>,
    offset: (f32, f32),
}

/// Une texture GPU à partir d'une image RGBA décodée.
///
/// `RenderImage` attend du BGRA (cf. `media::decode_image` et `vendor/gpui`),
/// donc les canaux rouge et bleu sont échangés ici, une seule fois, sur la
/// copie de travail. La source RGBA qui produit le JPEG final n'est jamais
/// touchée, et aucun échange ne se refait pendant un glisser ou un zoom.
///
/// `pub(super)` : le logo brouillon de `add_space.rs` réutilise exactement la
/// même conversion pour son aperçu, au lieu de passer du RGBA à `RenderImage`.
pub(super) fn texture(mut image: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}

impl CropSession {
    fn new(target: Target, source: image::RgbaImage) -> Self {
        // Deux réductions, une seule fois : l'image de travail (finesse au
        // zoom maximal) et sa version `PREVIEW_TEX` (netteté à zoom 1 sans
        // réduire six pixels en un, ce que le rendu sans mipmaps scintille).
        let working = image_crop::working_copy(&source);
        let size = working.dimensions();
        let light = image_crop::reduce(&working, image_crop::PREVIEW_TEX);
        let shared = light.dimensions() == size;
        let light = texture(light);
        let [r, g, b, a] = image_crop::background(&source).0;
        let fill = (a == 255).then(|| {
            gpui::Rgba {
                r: f32::from(r) / 255.,
                g: f32::from(g) / 255.,
                b: f32::from(b) / 255.,
                a: 1.,
            }
            .into()
        });
        Self {
            target,
            source,
            size,
            detail: if shared {
                light.clone()
            } else {
                texture(working)
            },
            light,
            zoom: 1.,
            offset: (0., 0.),
            fill,
            drag: None,
            #[cfg(debug_assertions)]
            crops_at_open: image_crop::crops(),
        }
    }

    /// Texture de l'aperçu pour le zoom courant : aucune reconstruction, on
    /// choisit seulement la résolution déjà chargée.
    fn texture(&self) -> Arc<RenderImage> {
        if self.zoom >= DETAIL_ZOOM {
            self.detail.clone()
        } else {
            self.light.clone()
        }
    }

    /// Rectangle du cadrage final, en pixels de l'image d'origine.
    pub(super) fn rect(&self) -> image_crop::CropRect {
        image_crop::crop_rect(
            self.source.width(),
            self.source.height(),
            self.zoom,
            self.offset,
            self.target.frame(),
        )
    }

    /// Zoom le plus faible : l'image entière dans le cadre.
    pub(super) fn min_zoom(&self) -> f32 {
        image_crop::min_zoom(self.source.width(), self.source.height(), self.target.frame())
    }

    /// Zoom et déplacement ne touchent plus l'image : la texture est déjà
    /// chargée et la mise en page la positionne. Le cadrage réel n'est
    /// calculé qu'à la validation.
    pub(super) fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(self.min_zoom(), image_crop::MAX_ZOOM);
        self.offset = image_crop::clamp_offset(
            self.offset,
            self.source.width(),
            self.source.height(),
            self.zoom,
            self.target.frame(),
        );
    }

    fn set_offset(&mut self, offset: (f32, f32)) {
        self.offset = image_crop::clamp_offset(
            offset,
            self.source.width(),
            self.source.height(),
            self.zoom,
            self.target.frame(),
        );
    }
}

/// Quatre polygones de coin, en coordonnées locales à la boîte, chacun borné
/// par l'arc de **son propre coin** (centre à `coin ± rayon`). L'ancienne
/// version traçait les arcs autour du centre du cadre même pour 12 px, ce qui
/// reliait les quatre coins au centre : une grande croix sombre sur l'image.
/// Le rayon est borné à la demi-boîte : pour le médaillon rond (`r = w/2`),
/// les quatre polygones couvrent exactement le carré moins le disque.
fn corner_mask_polygons(width: f32, height: f32, radius: f32) -> Vec<Vec<(f32, f32)>> {
    /// Segments par quart de cercle : à 260 px, l'écart au cercle est < 0,2 px.
    const SEGMENTS: usize = 24;
    let r = radius.max(0.).min(width.min(height) / 2.);
    [
        // (coin, centre de l'arc, angle de départ, angle d'arrivée)
        (
            (0., 0.),
            (r, r),
            -std::f32::consts::FRAC_PI_2,
            -std::f32::consts::PI,
        ),
        (
            (width, 0.),
            (width - r, r),
            -std::f32::consts::FRAC_PI_2,
            0.,
        ),
        (
            (width, height),
            (width - r, height - r),
            0.,
            std::f32::consts::FRAC_PI_2,
        ),
        (
            (0., height),
            (r, height - r),
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ),
    ]
    .into_iter()
    .map(|(coin, centre, depart, arrivee)| {
        let mut points = vec![coin];
        for step in 0..=SEGMENTS {
            let angle = depart + (arrivee - depart) * step as f32 / SEGMENTS as f32;
            points.push((centre.0 + r * angle.cos(), centre.1 + r * angle.sin()));
        }
        points
    })
    .collect()
}

/// Masque des quatre coins hors du galbe : GPUI rogne au rectangle, pas au
/// rayon, donc un aperçu rond montrerait les coins de l'image. Les polygones
/// concaves sont remplis par Lyon (`PathBuilder::fill`), pas tessellés à la
/// main : la géométrie ne touche que les quatre coins et suit le glisser sans
/// reconstruire l'image.
fn corner_mask(radius: f32, color: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            if width <= 0. || height <= 0. {
                return;
            }
            let mut path = gpui::PathBuilder::fill();
            for polygon in corner_mask_polygons(width, height, radius) {
                let mut points = polygon.into_iter();
                let Some(first) = points.next() else {
                    continue;
                };
                path.move_to(point(
                    bounds.origin.x + px(first.0),
                    bounds.origin.y + px(first.1),
                ));
                for (x, y) in points {
                    path.line_to(point(bounds.origin.x + px(x), bounds.origin.y + px(y)));
                }
                path.close();
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

impl SionApp {
    /// Ouvre l'éditeur sur une image déjà décodée.
    pub(super) fn open_crop(
        &mut self,
        target: Target,
        source: image::RgbaImage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.release_crop(window);
        let session = CropSession::new(target, source);
        let min = session.min_zoom();
        self.crop = Some(session);
        // Le curseur descend jusqu'au zoom où l'image tient entière : sa
        // borne change à chaque image (100 % reste l'image qui couvre juste).
        self.crop_zoom.update(cx, |slider, cx| {
            let state = std::mem::replace(slider, SliderState::new());
            *slider = state.min(min);
            slider.set_value(1., window, cx);
        });
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Décode puis ouvre l'éditeur ; l'erreur remonte à la surface ouvrante.
    pub(super) fn open_crop_bytes(
        &mut self,
        target: Target,
        bytes: &[u8],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> std::result::Result<(), String> {
        match image_crop::decode_for(bytes, &target) {
            Ok(source) => {
                self.open_crop(target, source, window, cx);
                Ok(())
            }
            Err(error) => Err(error.to_string()),
        }
    }

    /// Retire la session et libère ses deux textures de l'atlas : une session
    /// par ouverture, jamais une texture par mouvement de souris.
    fn release_crop(&mut self, window: &mut Window) -> Option<CropSession> {
        let session = self.crop.take()?;
        for texture in [session.light.clone(), session.detail.clone()] {
            let _ = window.drop_image(texture);
        }
        Some(session)
    }

    pub(super) fn crop_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.release_crop(window).is_some() {
            // Le focus revient à l'application, sinon Échap ne la ferme plus.
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Zoom par pas multiplicatifs (molette, curseur) : ×1,1 comme le canvas
    /// Tauri, de l'image entière à `MAX_ZOOM`.
    pub(super) fn crop_zoom_by(
        &mut self,
        factor: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.crop.as_mut() else {
            return;
        };
        session.set_zoom(session.zoom * factor);
        let zoom = session.zoom;
        self.crop_zoom
            .update(cx, |slider, cx| slider.set_value(zoom, window, cx));
        cx.notify();
    }

    /// Valide : recadre l'image d'origine (256 px, ou bandeau 3:1) et envoie le
    /// JPEG au niveau qui a ouvert l'éditeur.
    pub(super) fn crop_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.crop.as_ref() else {
            return;
        };
        let target = session.target.clone();
        let rect = session.rect();
        let source = session.source.clone();
        // Compté **avant** le recadrage final : c'est le nombre de découpes
        // faites pendant la session ouverte (glisser, molette). Le lire après
        // `final_image` y ajoutait la validation elle-même (1 au lieu de 0).
        #[cfg(debug_assertions)]
        let crops = self
            .preview_mode
            .then(|| image_crop::crops().saturating_sub(session.crops_at_open));
        let out = target.output(rect);
        let jpeg = match image_crop::final_image(&source, rect, out) {
            Ok(jpeg) => jpeg,
            Err(error) => {
                self.set_error(error.to_string());
                self.release_crop(window);
                self.focus.focus(window, cx);
                cx.notify();
                return;
            }
        };
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let payload = json!({
                "target": target.key(),
                "round": target.round(),
                "rect": { "x": rect.x, "y": rect.y, "side": rect.width, "width": rect.width, "height": rect.height },
                "clamped": {
                    "x": (rect.x * 100.).round() / 100.,
                    "y": (rect.y * 100.).round() / 100.,
                    "side": (rect.width * 100.).round() / 100.,
                    "width": (rect.width * 100.).round() / 100.,
                    "height": (rect.height * 100.).round() / 100.,
                },
                "frame": [target.frame().0, target.frame().1],
                "zoom": session.zoom,
                "min_zoom": session.min_zoom(),
                // Pixel du bord gauche, à mi-hauteur, du JPEG réellement
                // envoyé : la bande d'un dézoom, ou l'image sinon.
                "left_pixel": image::load_from_memory(&jpeg)
                    .ok()
                    .map(|image| {
                        let image = image.to_rgb8();
                        image.get_pixel(2, image.height() / 2).0
                    }),
                "offset": [session.offset.0, session.offset.1],
                "out": [out.0, out.1],
                "bytes": jpeg.len(),
                "mime": image_crop::mime(&jpeg),
                // Découpes CPU exécutées depuis l'ouverture de l'éditeur.
                "crops": crops.unwrap_or(0),
            });
            let _ = std::fs::write(
                self.backend.directory.join("preview-crop.json"),
                payload.to_string(),
            );
        }
        self.release_crop(window);
        self.focus.focus(window, cx);
        match target {
            Target::Account => {
                self.avatar_uploading = true;
                self.account_notice = None;
                if !self.preview_mode {
                    self.backend.dispatch(Action::ProfileAvatarUpload { jpeg });
                }
            }
            Target::Space(space) => {
                if !self.preview_mode {
                    let id = self.next_request();
                    self.backend
                        .dispatch(Action::SpaceAvatarUpload { id, space, jpeg });
                }
            }
            Target::SpaceDraft(name) => {
                // Création d'Espace : le JPEG reste en brouillon dans la
                // modale ; aucun téléversement tant que l'Espace n'existe pas.
                self.add_space_set_logo(name, jpeg, window);
            }
            Target::Room(room) => {
                if !self.preview_mode {
                    let id = self.next_request();
                    self.backend
                        .dispatch(Action::RoomAvatarUpload { id, room, jpeg });
                }
            }
            Target::Banner => {
                self.banner_uploading = true;
                self.account_notice = None;
                if !self.preview_mode {
                    self.backend.dispatch(Action::ProfileBannerUpload { jpeg });
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_image_cropper(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let viewport = window.viewport_size();
        let Some(session) = self.crop.as_ref() else {
            return div().into_any_element();
        };
        let round = session.target.round();
        let zoom = session.zoom;
        let texture = session.texture();
        let (image_width, image_height) = session.size;
        let dragging = session.drag.is_some();
        let cadre = session.target.frame();
        // Le cadre peint une bordure de 2 px : c'est sa boîte de contenu qui
        // porte l'image, aux proportions exactes du cadre (largeur − 4, et la
        // hauteur du même rapport). L'échelle et le déplacement y sont ajustés
        // de ce rapport, pour que la zone visible soit exactement le
        // rectangle envoyé à la validation. Carré : 260 de boîte, 256 de
        // contenu, comme avant.
        let ratio = (cadre.0 - 4.) / cadre.0;
        let contenu = (cadre.0 - 4., cadre.1 * ratio);
        let boite = (cadre.0, contenu.1 + 4.);
        let scale = image_crop::base_scale(image_width, image_height, cadre) * zoom * ratio;
        let width = image_width as f32 * scale;
        let height = image_height as f32 * scale;
        let left = (contenu.0 - width) / 2. + session.offset.0 * ratio;
        let top = (contenu.1 - height) / 2. + session.offset.1 * ratio;
        let rayon = if round { boite.0 / 2. } else { 12. };
        let frame = div()
            .id("image-cropper-frame")
            .relative()
            .flex_shrink_0()
            .w(px(boite.0))
            .h(px(boite.1))
            .overflow_hidden()
            .when(round, |d| d.rounded_full())
            .when(!round, |d| d.rounded(px(12.)))
            .border_2()
            .border_color(p.accent)
            .bg(session.fill.unwrap_or(p.highest))
            .cursor(if dragging {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if let Some(session) = this.crop.as_mut() {
                        session.drag = Some(CropDrag {
                            start: event.position,
                            offset: session.offset,
                        });
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some(session) = this.crop.as_mut() else {
                    return;
                };
                let Some(drag) = session.drag.as_ref() else {
                    return;
                };
                let dx = f32::from(event.position.x - drag.start.x);
                let dy = f32::from(event.position.y - drag.start.y);
                let before = session.offset;
                session.set_offset((drag.offset.0 + dx, drag.offset.1 + dy));
                // Une image par frame, et rien du tout quand le bord est atteint.
                if session.offset != before {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(session) = this.crop.as_mut() {
                        if session.drag.take().is_some() {
                            cx.notify();
                        }
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(session) = this.crop.as_mut() {
                        if session.drag.take().is_some() {
                            cx.notify();
                        }
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let delta = event.delta.pixel_delta(px(20.));
                if delta.y == px(0.) {
                    return;
                }
                // GPUI compte la molette vers le haut en positif
                // (`Lines { y: 3 }`), quand le navigateur de Tauri donne
                // `deltaY < 0` : le sens s'inverse ici.
                this.crop_zoom_by(if delta.y > px(0.) { 1.1 } else { 1. / 1.1 }, window, cx);
                cx.stop_propagation();
            }))
            // L'image est une texture déjà chargée : le glisser et la molette
            // ne déplacent que cette boîte, aucun pixel n'est recalculé. Le
            // recadrage réel n'a lieu qu'à « Utiliser ».
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .child(img(texture).size_full().object_fit(ObjectFit::Fill))
                    .child(self.record_bounds("image-cropper-image")),
            )
            .child(self.record_bounds("image-cropper-frame"));
        // GPUI rogne au rectangle, pas au rayon : le masque des coins est peint
        // par un canvas, au-dessus de l'image et sous la bordure intacte.
        let cadrage = div()
            .relative()
            .flex_shrink_0()
            .w(px(boite.0))
            .h(px(boite.1))
            .child(frame)
            .child(corner_mask(rayon, p.card));

        let panel = div()
            .id("image-cropper-dialog")
            .w(px(boite.0 + 40.))
            .max_h(relative(0.94))
            .relative()
            .p(px(20.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .shadow_lg()
            .child(self.record_bounds("image-cropper-dialog"))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.))
            // `occlude` : les hitboxes derrière (le voile qui ferme au clic
            // dehors) ne voient pas les clics dans la fenêtre. `stop_propagation`
            // seul laissait le voile se refermer sur un clic dans le panneau.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_shrink_0()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t("cropper.title"))
                    .child(self.record_bounds("image-cropper-title")),
            )
            .child(cadrage)
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .child(Slider::new(&self.crop_zoom))
                            .child(self.record_bounds("crop-zoom-slider")),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(format!("{:.0} %", zoom * 100.))
                            .child(self.record_bounds("crop-zoom-value")),
                    ),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .text_size(px(11.))
                    .line_height(relative(1.4))
                    .text_color(p.muted)
                    .child(t("cropper.hint"))
                    .child(self.record_bounds("crop-hint")),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        self.control("crop-cancel", UiAction::CropCancel, cx)
                            .relative()
                            .px(px(16.))
                            .py(px(8.))
                            .min_h(px(34.))
                            .rounded(px(10.))
                            .bg(p.highest)
                            .text_size(px(13.))
                            .text_color(p.text)
                            .child(t("auth.cancel"))
                            .child(self.record_bounds("crop-cancel")),
                    )
                    .child(
                        self.filled_button(
                            "crop-confirm",
                            t("cropper.confirm"),
                            UiAction::CropConfirm,
                            cx,
                        )
                        .relative()
                        .rounded(px(10.))
                        .px(px(16.))
                        .child(self.record_bounds("crop-confirm")),
                    ),
            );

        // La fenêtre reste dans la surface utile même sur une petite fenêtre.
        let width = (boite.0 + 40.).min(f32::from(viewport.width) - 24.);
        self.modal_backdrop(
            "image-cropper",
            gpui::rgba(0x00000080),
            Some(|this, window, cx| this.crop_cancel(window, cx)),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(panel.w(px(width.max(240.))))
        .child(self.record_bounds("image-cropper"))
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{corner_mask_polygons, texture};
    use image::Rgba;

    #[test]
    fn la_texture_echange_rouge_et_bleu_une_seule_fois() {
        let source = image::RgbaImage::from_pixel(2, 2, Rgba([214, 88, 74, 255]));
        let intact = source.clone();
        let texture = texture(source);
        let bgra = texture.as_bytes(0).expect("une image");
        // RenderImage attend du BGRA : B=74, G=88, R=214.
        assert_eq!(&bgra[..4], &[74, 88, 214, 255]);
        // La source RGBA qui produit le JPEG final n'est pas teintée.
        assert_eq!(intact.get_pixel(0, 0).0, [214, 88, 74, 255]);
    }

    #[test]
    fn la_texture_convertit_aussi_une_image_decodee_depuis_un_jpeg() {
        let source = image::RgbaImage::from_pixel(8, 8, Rgba([214, 88, 74, 255]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode_image(&source)
            .unwrap();
        let decoded = image::load_from_memory(&jpeg).unwrap().to_rgba8();
        let texture = texture(decoded);
        let bgra = texture.as_bytes(0).expect("une image");
        assert!(
            bgra[0] < 120 && bgra[2] > 170,
            "canaux non échangés : {:?}",
            &bgra[..4]
        );
    }

    #[test]
    fn le_masque_carre_ne_relie_pas_les_coins_au_centre() {
        let polygons = corner_mask_polygons(260., 260., 12.);
        for (index, polygon) in polygons.iter().enumerate() {
            for &(x, y) in polygon {
                let distance = ((x - 130.).powi(2) + (y - 130.).powi(2)).sqrt();
                assert!(
                    distance > 100.,
                    "coin {index} relié au centre : ({x}, {y}) à {distance} px"
                );
            }
        }
    }

    #[test]
    fn le_masque_rond_couvre_le_carre_moins_le_disque() {
        let polygons = corner_mask_polygons(260., 260., 130.);
        for polygon in &polygons {
            for &(x, y) in polygon {
                let distance = ((x - 130.).powi(2) + (y - 130.).powi(2)).sqrt();
                assert!(
                    (distance - 130.).abs() < 0.5 || distance > 183.,
                    "point hors du disque et hors du coin : ({x}, {y}) à {distance} px"
                );
            }
        }
    }
}
