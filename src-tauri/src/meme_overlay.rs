//! Lecteur d'overlay des mèmes partagé par les clients Tauri et GPUI.
//! Les adaptateurs fournissent un fichier local, la police et les callbacks
//! d'annulation/audio. Aucun type Tauri ou GPUI n'entre dans ce moteur.
use ab_glyph::{Font, PxScale, ScaleFont};
use std::io::Read;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tiny_skia::{
    Color, FillRule, FilterQuality, IntSize, Paint, Path, PathBuilder, Pattern, Pixmap, SpreadMode,
    Stroke, Transform,
};
#[cfg(target_os = "linux")]
#[path = "meme_pop_wayland.rs"]
mod wayland;
#[cfg(target_os = "windows")]
#[path = "meme_pop_win32.rs"]
mod win32;
#[cfg(target_os = "linux")]
#[path = "meme_pop_x11.rs"]
mod x11;

/// Boîte où tient la vidéo, en pixels d'écran. Assez grande pour se voir en
/// pleine partie, assez petite pour ne masquer qu'un coin de l'action.
const BOITE_LARGEUR: u32 = 420;
const BOITE_HAUTEUR: u32 = 320;
/// Une vidéo minuscule n'est pas agrandie au-delà : on verrait ses pixels.
const AGRANDISSEMENT_MAX: f32 = 2.0;
/// Place autour de la vidéo pour son ombre.
const MARGE: u32 = 16;
/// Distance minimale entre le meme et les bords de l'écran.
const MARGE_ECRAN: i32 = 24;
const RAYON: f32 = 14.0;
/// Au-delà, le meme est coupé : c'est une réaction, pas un film.
pub const DUREE_MAX_S: f64 = sion_inference::meme_prepare::MAX_DURATION_MS as f64 / 1000.;
const IMAGES_PAR_SECONDE: u32 = 30;
/// Au-delà, les memes suivants sont ignorés : trois vidéos à la fois, c'est
/// déjà beaucoup par-dessus une partie.
const SIMULTANES_MAX: usize = 3;
const FONDU_ENTREE: Duration = Duration::from_millis(180);
const FONDU_SORTIE: Duration = Duration::from_millis(260);

static EN_COURS: AtomicUsize = AtomicUsize::new(0);
/// Incrémenté par `memeboard_arreter` : chaque meme retient la valeur de son
/// départ et se retire dès qu'elle change.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Une place parmi les `SIMULTANES_MAX`, rendue à la fin du meme — y compris
/// sur erreur ou panique.
struct Place;

impl Place {
    fn prendre() -> Option<Place> {
        let avant = EN_COURS.fetch_add(1, Ordering::AcqRel);
        if avant >= SIMULTANES_MAX {
            EN_COURS.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Place)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        EN_COURS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Réservation avant le téléchargement : trois lectures au plus, y compris
/// celles qui attendent encore leur fichier. Un arrêt les invalide aussi.
pub struct Requete {
    _place: Place,
    jeton: Jeton,
}

#[derive(Clone, Copy)]
pub struct Jeton(u64);

/// Une image possédée avec son horodatage, sans type de client graphique.
pub struct ImageDecodee {
    pub image: Pixmap,
    pub temps: crate::video_timing::ImageTemps,
}

/// Un autre moteur peut fournir les pixels au même overlay natif. Le client
/// conserve sa bibliothèque et son annulation dans la fermeture `suivante`.
pub struct SourceDecodee {
    pub largeur: u32,
    pub hauteur: u32,
    pub duree: f64,
    pub son: Vec<i16>,
    pub suivante: Box<dyn FnMut(&dyn Fn() -> bool) -> Result<Option<ImageDecodee>, String> + Send>,
}
impl Jeton {
    pub fn annule(self) -> bool {
        GENERATION.load(Ordering::Acquire) != self.0
    }
}

impl Requete {
    pub fn prendre() -> Option<Self> {
        let generation = GENERATION.load(Ordering::Acquire);
        Some(Self {
            _place: Place::prendre()?,
            jeton: Jeton(generation),
        })
    }
    pub fn jeton(&self) -> Jeton {
        self.jeton
    }
    pub fn lire_decodee(
        self,
        source: SourceDecodee,
        emetteur: Option<&str>,
        font: Option<&ab_glyph::FontRef<'_>>,
        interrompu: impl Fn() -> bool,
        jouer_son: impl FnOnce(Vec<i16>),
    ) -> Result<(), String> {
        let retire = || self.jeton.annule() || interrompu();
        presenter_source(source, emetteur, font, retire, jouer_son)
    }
    pub fn lire(
        self,
        ffmpeg: &str,
        chemin: &str,
        emetteur: Option<&str>,
        font: Option<&ab_glyph::FontRef<'_>>,
        interrompu: impl Fn() -> bool,
        jouer_son: impl FnOnce(Vec<i16>),
    ) -> Result<(), String> {
        lire(
            ffmpeg,
            chemin,
            emetteur,
            self.jeton(),
            font,
            interrompu,
            jouer_son,
        )
    }
}

pub fn arreter() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// La lecture elle-même, sans rien de l'application : `jouer_son` reçoit la
/// bande-son au moment où la première image paraît.
fn lire(
    ffmpeg: &str,
    chemin: &str,
    emetteur: Option<&str>,
    jeton: Jeton,
    font: Option<&ab_glyph::FontRef<'_>>,
    interrompu: impl Fn() -> bool,
    jouer_son: impl FnOnce(Vec<i16>),
) -> Result<(), String> {
    let retire = || jeton.annule() || interrompu();
    if retire() {
        return Ok(());
    }
    let (vl, vh, duree) = crate::probe_video(ffmpeg, std::path::Path::new(chemin))
        .ok_or_else(|| format!("meme illisible : {chemin}"))?;
    let (l, h) = taille_affichee(vl, vh);
    let son = decoder_son(ffmpeg, chemin);
    if retire() {
        return Ok(());
    }

    // Dimensions IMPOSÉES à ffmpeg, jamais supposées — voir `lecteur_video`.
    let mut enfant = crate::hidden_command(ffmpeg)
        .args([
            "-hide_banner",
            "-nostdin",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-nostats",
            "-loglevel",
            "level+info",
            "-i",
        ])
        .arg(chemin)
        .args([
            "-t",
            &DUREE_MAX_S.to_string(),
            "-vf",
            &format!("scale={l}:{h}:flags=bicubic,setsar=1,showinfo=checksum=0"),
            "-an",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-fps_mode",
            "passthrough",
            "-",
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("lancement de ffmpeg : {e}"))?;
    let mut sortie = enfant
        .stdout
        .take()
        .ok_or("sortie de ffmpeg indisponible")?;
    let horodatages =
        crate::video_timing::horodatages(enfant.stderr.take().ok_or("horodatages indisponibles")?)
            .map_err(|e| format!("horodatage du meme : {e}"))?;

    let mut tampon = vec![0u8; l as usize * h as usize * 4];
    let source = SourceDecodee {
        largeur: vl,
        hauteur: vh,
        duree,
        son,
        suivante: Box::new(move |retire| {
            if retire() || sortie.read_exact(&mut tampon).is_err() {
                return Ok(None);
            }
            let temps = horodatages
                .recv_timeout(Duration::from_secs(2))
                .map_err(|e| format!("horodatage du mème : {e}"))?;
            Ok(image_depuis_rgba(&tampon, l, h).map(|image| ImageDecodee { image, temps }))
        }),
    };
    let resultat = presenter_source(source, emetteur, font, retire, jouer_son);

    let _ = enfant.kill();
    let _ = enfant.wait();
    resultat
}

/// Présentation commune : coins, ombre, émetteur, position, fondus et son.
fn presenter_source(
    mut source: SourceDecodee,
    emetteur: Option<&str>,
    font: Option<&ab_glyph::FontRef<'_>>,
    retire: impl Fn() -> bool,
    jouer_son: impl FnOnce(Vec<i16>),
) -> Result<(), String> {
    if retire() {
        return Ok(());
    }
    let (l, h) = taille_affichee(source.largeur, source.hauteur);
    let duree = source.duree;
    let son = std::mem::take(&mut source.son);
    let duree_son = Duration::from_secs_f64(son.len() as f64 / 48_000.0);
    let cadre = Cadre::new(l, h, emetteur, font);
    let (fl, fh) = (cadre.largeur(), cadre.hauteur());
    let mut fenetre = Fenetre::ouvrir(fl, fh, |el, eh| position_aleatoire(el, eh, fl, fh))?;
    let mut toile = Pixmap::new(fl, fh).ok_or("toile du meme")?;
    let mut bgra = vec![0u8; fl as usize * fh as usize * 4];
    let mut image: Option<Pixmap> = None;
    let mut debut: Option<Instant> = None;
    let mut son = Some((son, jouer_son));
    let mut fin_image = Duration::ZERO;
    let mut entree_finie = false;

    while !retire() {
        let Some(decodee) = (source.suivante)(&retire)? else {
            break;
        };
        let temps = decodee.temps;
        let depart = *debut.get_or_insert_with(Instant::now);
        while depart.elapsed() < temps.position && !retire() {
            // Les GIF peu cadencés ne doivent pas rester transparents jusqu'à
            // leur deuxième image. Le fondu ne dépend pas du rythme du codec.
            if !entree_finie {
                if let Some(i) = image.as_ref() {
                    let opacite =
                        (depart.elapsed().as_secs_f32() / FONDU_ENTREE.as_secs_f32()).min(1.);
                    cadre.peindre(&mut toile, i, opacite);
                    vers_bgra(&toile, &mut bgra);
                    fenetre.presenter(&bgra)?;
                    entree_finie = opacite >= 1.;
                }
            }
            std::thread::sleep((temps.position - depart.elapsed().min(temps.position)).min(
                Duration::from_millis(if entree_finie {
                    5
                } else {
                    1000 / IMAGES_PAR_SECONDE as u64
                }),
            ));
        }
        if retire() {
            break;
        }
        image = Some(decodee.image);
        fin_image = temps.position + temps.duree;
        // Le son part avec la première image : ffmpeg met quelques
        // dizaines de millisecondes à livrer l'image, et un son lancé
        // avant se serait décalé d'autant.
        let opacite = (depart.elapsed().as_secs_f32() / FONDU_ENTREE.as_secs_f32()).min(1.0);
        entree_finie = opacite >= 1.;
        if let Some(i) = image.as_ref() {
            cadre.peindre(&mut toile, i, opacite);
            vers_bgra(&toile, &mut bgra);
            fenetre.presenter(&bgra)?;
            if let Some((samples, jouer_son)) = son.take() {
                jouer_son(samples);
            }
        }
    }

    // Le tube peut être vide avant que la dernière image et les derniers
    // échantillons aient été joués. Le fondu commence après leur durée.
    let fin_media = Duration::from_secs_f64(duree.clamp(0.0, DUREE_MAX_S))
        .max(duree_son)
        .max(fin_image)
        .max(FONDU_ENTREE);
    if let Some(debut) = debut {
        while debut.elapsed() < fin_media && !retire() {
            if !entree_finie {
                if let Some(i) = image.as_ref() {
                    let opacite =
                        (debut.elapsed().as_secs_f32() / FONDU_ENTREE.as_secs_f32()).min(1.);
                    cadre.peindre(&mut toile, i, opacite);
                    vers_bgra(&toile, &mut bgra);
                    fenetre.presenter(&bgra)?;
                    entree_finie = opacite >= 1.;
                }
            }
            std::thread::sleep(Duration::from_millis(if entree_finie {
                5
            } else {
                1000 / IMAGES_PAR_SECONDE as u64
            }));
        }
    }

    // Fondu de sortie sur la dernière image : un meme qui disparaît d'un
    // coup donne l'impression d'avoir planté.
    if let Some(i) = image.as_ref() {
        let fin = Instant::now();
        loop {
            if retire() {
                break;
            }
            let t = fin.elapsed().as_secs_f32() / FONDU_SORTIE.as_secs_f32();
            if t >= 1.0 {
                break;
            }
            cadre.peindre(&mut toile, i, 1.0 - t);
            vers_bgra(&toile, &mut bgra);
            fenetre.presenter(&bgra)?;
            std::thread::sleep(Duration::from_millis(1000 / IMAGES_PAR_SECONDE as u64));
        }
    }
    Ok(())
}

/// Taille de la vidéo à l'écran : dans la boîte, proportions gardées,
/// dimensions paires pour ffmpeg.
fn taille_affichee(l: u32, h: u32) -> (u32, u32) {
    let (l, h) = (l.max(1) as f32, h.max(1) as f32);
    let echelle = (BOITE_LARGEUR as f32 / l)
        .min(BOITE_HAUTEUR as f32 / h)
        .min(AGRANDISSEMENT_MAX);
    let pair = |v: f32| (((v / 2.0).round() as u32) * 2).max(2);
    (pair(l * echelle), pair(h * echelle))
}

/// Une place au hasard sur l'écran, loin des bords.
fn position_aleatoire(ecran_l: u32, ecran_h: u32, l: u32, h: u32) -> (i32, i32) {
    let mut graine = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15)
        | 1;
    // xorshift : un tirage par meme n'appelle pas une dépendance de plus.
    let mut tirer = |borne: i32| -> i32 {
        graine ^= graine << 13;
        graine ^= graine >> 7;
        graine ^= graine << 17;
        if borne <= 0 {
            0
        } else {
            (graine % borne as u64) as i32
        }
    };
    let libre_x = ecran_l as i32 - l as i32 - 2 * MARGE_ECRAN;
    let libre_y = ecran_h as i32 - h as i32 - 2 * MARGE_ECRAN;
    (
        MARGE_ECRAN.min((ecran_l as i32 - l as i32).max(0) / 2) + tirer(libre_x + 1),
        MARGE_ECRAN.min((ecran_h as i32 - h as i32).max(0) / 2) + tirer(libre_y + 1),
    )
}

/// Bande-son entière, mono 48 kHz : le format du mixeur de la soundboard.
/// Vide si le meme est muet — un GIF, typiquement.
fn decoder_son(ffmpeg: &str, chemin: &str) -> Vec<i16> {
    let sortie = crate::hidden_command(ffmpeg)
        .args([
            "-hide_banner",
            "-nostdin",
            "-threads",
            "1",
            "-loglevel",
            "error",
            "-i",
        ])
        .arg(chemin)
        .args([
            "-t",
            &DUREE_MAX_S.to_string(),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-f",
            "s16le",
            "-",
        ])
        .stderr(std::process::Stdio::null())
        .output();
    match sortie {
        Ok(s) if s.status.success() => s
            .stdout
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]))
            .collect(),
        _ => Vec::new(),
    }
}

/// Image RGBA de ffmpeg vers un pixmap. tiny-skia veut de l'alpha
/// pré-multiplié : un GIF à fond transparent garde ainsi ses bords propres.
/// `pub(crate)` : le test de pré-multiplication vit dans `meme_pop`.
pub(crate) fn image_depuis_rgba(rgba: &[u8], l: u32, h: u32) -> Option<Pixmap> {
    let mut donnees = rgba.to_vec();
    for px in donnees.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(donnees, IntSize::from_wh(l, h)?)
}

/// RGBA pré-multiplié de tiny-skia vers le BGRA pré-multiplié qu'attendent
/// les trois plateformes : seuls le rouge et le bleu s'échangent.
fn vers_bgra(toile: &Pixmap, bgra: &mut [u8]) {
    for (d, s) in bgra.chunks_exact_mut(4).zip(toile.data().chunks_exact(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
}

fn rectangle_arrondi(x: f32, y: f32, l: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(l / 2.0).min(h / 2.0).max(0.0);
    let c = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + l - r, y);
    pb.cubic_to(x + l - r + c, y, x + l, y + r - c, x + l, y + r);
    pb.line_to(x + l, y + h - r);
    pb.cubic_to(x + l, y + h - r + c, x + l - r + c, y + h, x + l - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - c, y + h, x, y + h - r + c, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - c, x + r - c, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Ce qui entoure la vidéo : ombre, coins arrondis, liseré, et le nom de qui
/// l'a envoyée.
struct Cadre {
    l: u32,
    h: u32,
    ombre: Pixmap,
    pastille: Option<Pixmap>,
}

impl Cadre {
    fn new(l: u32, h: u32, emetteur: Option<&str>, font: Option<&ab_glyph::FontRef<'_>>) -> Self {
        let (fl, fh) = (l + 2 * MARGE, h + 2 * MARGE);
        // L'ombre ne change pas d'une image à l'autre : peinte une fois. Des
        // anneaux concentriques peu opaques font un flou convenable, tiny-skia
        // n'en ayant pas.
        let mut ombre = Pixmap::new(fl, fh).expect("dimensions non nulles");
        let m = MARGE as f32;
        for i in (1..=6).rev() {
            let e = i as f32 * (m / 6.0);
            let mut peinture = Paint::default();
            peinture.set_color(Color::from_rgba(0.0, 0.0, 0.0, 0.07).unwrap_or(Color::BLACK));
            peinture.anti_alias = true;
            if let Some(chemin) = rectangle_arrondi(
                m - e,
                m - e + 3.0,
                l as f32 + 2.0 * e,
                h as f32 + 2.0 * e,
                RAYON + e,
            ) {
                ombre.fill_path(
                    &chemin,
                    &peinture,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        Cadre {
            l,
            h,
            ombre,
            pastille: emetteur
                .filter(|n| !n.trim().is_empty())
                .and_then(|nom| pastille(nom, font?)),
        }
    }

    fn largeur(&self) -> u32 {
        self.l + 2 * MARGE
    }

    fn hauteur(&self) -> u32 {
        self.h + 2 * MARGE
    }

    fn peindre(&self, toile: &mut Pixmap, image: &Pixmap, opacite: f32) {
        toile.fill(Color::TRANSPARENT);
        let opacite = opacite.clamp(0.0, 1.0);
        let fondu = tiny_skia::PixmapPaint {
            opacity: opacite,
            ..Default::default()
        };
        toile.draw_pixmap(
            0,
            0,
            self.ombre.as_ref(),
            &fondu,
            Transform::identity(),
            None,
        );

        let m = MARGE as f32;
        let Some(cadre) = rectangle_arrondi(m, m, self.l as f32, self.h as f32, RAYON) else {
            return;
        };
        let mut peinture = Paint::default();
        peinture.anti_alias = true;
        peinture.shader = Pattern::new(
            image.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Nearest,
            opacite,
            Transform::from_scale(
                self.l as f32 / image.width() as f32,
                self.h as f32 / image.height() as f32,
            )
            .post_translate(m, m),
        );
        toile.fill_path(
            &cadre,
            &peinture,
            FillRule::Winding,
            Transform::identity(),
            None,
        );

        // Liseré clair : détache le meme d'un jeu sombre.
        let mut trait_ = Paint::default();
        trait_.anti_alias = true;
        trait_.set_color(Color::from_rgba(1.0, 1.0, 1.0, 0.14 * opacite).unwrap_or(Color::WHITE));
        toile.stroke_path(
            &cadre,
            &trait_,
            &Stroke {
                width: 1.0,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );

        if let Some(p) = self.pastille.as_ref() {
            toile.draw_pixmap(
                MARGE as i32 + 10,
                MARGE as i32 + 10,
                p.as_ref(),
                &fondu,
                Transform::identity(),
                None,
            );
        }
    }
}

/// Le nom de l'expéditeur, dans une pastille sombre. Peinte une fois.
fn pastille(nom: &str, font: &ab_glyph::FontRef<'_>) -> Option<Pixmap> {
    const CORPS: f32 = 14.0;
    const MAX_CARACTERES: usize = 24;
    let nom: String = if nom.chars().count() > MAX_CARACTERES {
        nom.chars().take(MAX_CARACTERES - 1).collect::<String>() + "…"
    } else {
        nom.to_string()
    };
    let echelle = PxScale::from(CORPS);
    let f = font.as_scaled(echelle);
    let texte_l: f32 = nom.chars().map(|c| f.h_advance(f.glyph_id(c))).sum();
    let (pad_x, pad_y) = (9.0, 4.0);
    let l = (texte_l + 2.0 * pad_x).ceil() as u32;
    let h = (f.ascent() - f.descent() + 2.0 * pad_y).ceil() as u32;
    let mut p = Pixmap::new(l.max(1), h.max(1))?;
    let mut fond = Paint::default();
    fond.anti_alias = true;
    fond.set_color(Color::from_rgba(0.0, 0.0, 0.0, 0.6)?);
    let chemin = rectangle_arrondi(0.0, 0.0, l as f32, h as f32, h as f32 / 2.0)?;
    p.fill_path(
        &chemin,
        &fond,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    let (pl, ph) = (p.width() as i32, p.height() as i32);
    let donnees = p.data_mut();
    let base = pad_y + f.ascent();
    let mut stylo = pad_x;
    for c in nom.chars() {
        let id = f.glyph_id(c);
        let glyphe = id.with_scale_and_position(echelle, ab_glyph::point(stylo, base));
        if let Some(contour) = font.outline_glyph(glyphe) {
            let boite = contour.px_bounds();
            contour.draw(|gx, gy, couverture| {
                let x = boite.min.x as i32 + gx as i32;
                let y = boite.min.y as i32 + gy as i32;
                if x < 0 || y < 0 || x >= pl || y >= ph {
                    return;
                }
                let i = (y * pl + x) as usize * 4;
                let a = couverture.clamp(0.0, 1.0);
                for canal in 0..4 {
                    let d = &mut donnees[i + canal];
                    *d = (255.0 * a + *d as f32 * (1.0 - a)).round() as u8;
                }
            });
        }
        stylo += f.h_advance(id);
    }
    Some(p)
}

/// La fenêtre de la plateforme. Sous Linux, Wayland d'abord — seul
/// layer-shell passe au-dessus d'un jeu en plein écran — puis X11.
enum Fenetre {
    #[cfg(target_os = "linux")]
    Wayland(wayland::FenetreWayland),
    #[cfg(target_os = "linux")]
    X11(x11::FenetreX11),
    #[cfg(target_os = "windows")]
    Win32(win32::FenetreWin32),
}

impl Fenetre {
    /// Ouvre une fenêtre de `l`×`h` pixels. `placer` reçoit la taille de
    /// l'écran et rend le coin haut gauche voulu.
    #[allow(unused_variables, unused_mut)]
    fn ouvrir(
        l: u32,
        h: u32,
        mut placer: impl FnMut(u32, u32) -> (i32, i32),
    ) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                match wayland::FenetreWayland::ouvrir(l, h, &mut placer) {
                    Ok(f) => {
                        log::info!("[Sion][meme] overlay Wayland {l}×{h}");
                        return Ok(Fenetre::Wayland(f));
                    }
                    Err(e) => log::info!("[Sion][meme] layer-shell indisponible ({e}) — repli X11"),
                }
            }
            x11::FenetreX11::ouvrir(l, h, &mut placer).map(|f| {
                log::info!("[Sion][meme] overlay X11 {l}×{h}");
                Fenetre::X11(f)
            })
        }
        #[cfg(target_os = "windows")]
        {
            win32::FenetreWin32::ouvrir(l, h, &mut placer).map(Fenetre::Win32)
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            Err("memes non pris en charge sur cette plateforme".into())
        }
    }

    /// `bgra` : `l`×`h` pixels BGRA pré-multipliés.
    #[allow(unused_variables)]
    fn presenter(&mut self, bgra: &[u8]) -> Result<(), String> {
        match self {
            #[cfg(target_os = "linux")]
            Fenetre::Wayland(f) => f.presenter(bgra),
            #[cfg(target_os = "linux")]
            Fenetre::X11(f) => f.presenter(bgra),
            #[cfg(target_os = "windows")]
            Fenetre::Win32(f) => f.presenter(bgra),
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_meme_tient_dans_sa_boite_sans_etre_deforme() {
        let (l, h) = taille_affichee(1920, 1080);
        assert!(l <= BOITE_LARGEUR && h <= BOITE_HAUTEUR);
        assert!((l as f32 / h as f32 - 16.0 / 9.0).abs() < 0.02);
        let (l, h) = taille_affichee(720, 1280);
        assert!(l <= BOITE_LARGEUR && h <= BOITE_HAUTEUR);
        assert_eq!((l % 2, h % 2), (0, 0));
    }

    #[test]
    fn un_petit_gif_est_agrandi_mais_pas_trop() {
        let (l, _) = taille_affichee(100, 100);
        assert_eq!(l, (100.0 * AGRANDISSEMENT_MAX) as u32);
    }

    #[test]
    fn la_transparence_du_gif_reste_premultipliee_en_bgra() {
        let image = image_depuis_rgba(&[200, 100, 50, 128, 255, 80, 40, 0], 2, 1).unwrap();
        let mut bgra = [0; 8];
        vers_bgra(&image, &mut bgra);
        assert_eq!(bgra, [25, 50, 100, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn le_meme_tombe_toujours_dans_l_ecran() {
        for _ in 0..200 {
            let (x, y) = position_aleatoire(1920, 1080, 452, 352);
            assert!(x >= MARGE_ECRAN && x + 452 <= 1920 - MARGE_ECRAN, "x = {x}");
            assert!(y >= MARGE_ECRAN && y + 352 <= 1080 - MARGE_ECRAN, "y = {y}");
        }
        // Écran plus petit que le meme : collé en haut à gauche, sans panique.
        assert_eq!(position_aleatoire(200, 100, 452, 352), (0, 0));
    }

    #[test]
    fn trois_memes_a_la_fois_et_pas_un_de_plus() {
        let places: Vec<_> = (0..SIMULTANES_MAX)
            .filter_map(|_| Place::prendre())
            .collect();
        assert_eq!(places.len(), SIMULTANES_MAX);
        assert!(Place::prendre().is_none());
        drop(places);
        assert!(Place::prendre().is_some());
    }

    #[test]
    fn arreter_annule_aussi_une_requete_en_attente() {
        let requete = Requete::prendre().unwrap();
        let jeton = requete.jeton();
        assert!(!jeton.annule());
        arreter();
        assert!(jeton.annule());
        // Même un fichier absent ne doit plus être ouvert après annulation.
        requete
            .lire(
                "ffmpeg",
                "/absent.mp4",
                None,
                None,
                || false,
                |_| panic!("son après annulation"),
            )
            .unwrap();
        assert!(!Requete::prendre().unwrap().jeton().annule());
    }
}
