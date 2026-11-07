//! Memes : de courtes vidéos qui surgissent par-dessus l'écran — jeux
//! compris — chez tous les participants du salon vocal.
//!
//! ## Une fenêtre par meme, pas l'overlay des curseurs
//!
//! L'overlay des curseurs couvre tout l'écran, et sous X11 comme sous Windows
//! il reconvertit l'écran entier à chaque image. Supportable pour quelques
//! ondes de clic ; pas pour une vidéo à trente images par seconde pendant dix
//! secondes, en plein jeu. Il est aussi lié au partage d'écran, qui l'ouvre et
//! le ferme. Chaque meme a donc sa propre petite fenêtre, à sa taille, faite
//! des mêmes briques : layer-shell sous Wayland — la seule couche qui passe
//! au-dessus d'un jeu en plein écran —, fenêtre ARGB sous X11, fenêtre
//! « layered » sous Windows.
//!
//! ## Image et son
//!
//! L'image est décodée par ffmpeg et présentée à son PTS, comme pour le
//! lecteur vidéo : rien n'est gardé en mémoire au-delà de l'image courante.
//! Le son emprunte le chemin de la soundboard : mixé dans le rendu WebRTC,
//! donc vu par l'annulation d'écho, et jeté en sourdine.
//!
//! ## Sourdine
//!
//! En sourdine, un meme ne fait RIEN — ni image ni son. Un meme sans son n'est
//! qu'à moitié un meme, et la sourdine sert souvent à dire « je ne suis pas
//! là ». Un meme en cours se retire si la sourdine tombe pendant sa lecture.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
pub use crate::meme_overlay::DUREE_MAX_S;

/// Fait surgir un meme.
///
/// `source` est un fichier local ou une URL — ramenée en cache, jamais passée
/// à ffmpeg (voir `lecteur_video::ramener_en_local`). `emetteur` est le nom
/// affiché sur le meme. Rend la main aussitôt : la lecture se fait sur un fil.
#[tauri::command]
pub fn memeboard_jouer(
    app: tauri::AppHandle<crate::TauriRuntime>,
    source: String,
    gain: f32,
    emetteur: Option<String>,
    ffmpeg_path: Option<String>,
) -> Result<(), String> {
    if crate::voice_native::en_sourdine() {
        return Ok(());
    }
    let Some(requete) = crate::meme_overlay::Requete::prendre() else {
        log::info!("[Sion][meme] déjà trois memes à l'écran — ignoré");
        return Ok(());
    };
    let gain = if gain.is_finite() { gain.clamp(0.0, 3.0) } else { 1.0 };
    // Relevée MAINTENANT, avant le téléchargement : une memeboard coupée
    // pendant qu'il dure doit empêcher le meme de surgir à son terme.
    std::thread::Builder::new()
        .name("sion-meme".into())
        .spawn(move || {
            let issue = jouer(
                &app,
                &source,
                gain,
                emetteur.as_deref(),
                ffmpeg_path.as_deref(),
                requete,
            );
            if let Err(e) = issue {
                log::warn!("[Sion][meme] {e}");
            }
        })
        .map_err(|e| format!("fil du meme : {e}"))?;
    Ok(())
}

/// Retire tous les memes à l'écran — la memeboard vient d'être coupée.
#[tauri::command]
pub fn memeboard_arreter() {
    crate::meme_overlay::arreter();
}

fn jouer(
    app: &tauri::AppHandle<crate::TauriRuntime>,
    source: &str,
    gain: f32,
    emetteur: Option<&str>,
    ffmpeg_path: Option<&str>,
    requete: crate::meme_overlay::Requete,
) -> Result<(), String> {
    let gere = crate::managed_ffmpeg_path(app).map(|p| p.to_string_lossy().into_owned());
    let ffmpeg = crate::resolve_ffmpeg(ffmpeg_path, gere.as_deref());
    // La source vient d'un pair : plafonnée, pour qu'aucun client ne fasse
    // télécharger un film entier à tout le salon en le faisant passer pour
    // un meme. Un meme préparé ici pèse au plus `POIDS_MAX`.
    let chemin = crate::lecteur_video::ramener_en_local_plafonne(app, source, 2 * POIDS_MAX)?;
    requete.lire(&ffmpeg, &chemin, emetteur, crate::cursor_overlay::font(), crate::voice_native::en_sourdine, |samples| {
        crate::voice_native::jouer_clip_de_pair(app, samples, gain)
    })
}

/// Côté maximal d'un meme envoyé : la boîte d'affichage, arrondie. Au-delà,
/// on paierait en poids ce que personne ne verra.
const COTE_MAX_ENVOI: u32 = 480;
/// Poids maximal d'un meme envoyé. Tout le salon le télécharge au premier
/// déclenchement : un meme lourd arriverait après la blague.
const POIDS_MAX: u64 = 3 * 1024 * 1024;

/// Un meme prêt à envoyer : fichiers dans le dossier média temporaire, que le
/// front relit par `read_media`.
#[derive(serde::Serialize)]
pub struct MemePrepare {
    pub video: String,
    pub mime: String,
    pub apercu: Option<String>,
    pub apercu_mime: Option<String>,
    pub largeur: u32,
    pub hauteur: u32,
    pub duree_ms: u64,
    pub taille: u64,
}

/// Découpe et réencode un meme avant l'envoi.
///
/// `debut_ms` et `duree_ms` choisissent l'extrait ; la durée est bornée à
/// `DUREE_MAX_S`. Une vidéo devient du MP4 H.264 compact ; un GIF reste un
/// GIF, pour garder sa transparence — ffmpeg la rend telle quelle au moment
/// de l'afficher. S'y ajoute un aperçu WebP animé pour la grille du panneau,
/// que la vue web sait animer sans GStreamer.
#[tauri::command]
pub async fn memeboard_preparer(
    app: tauri::AppHandle<crate::TauriRuntime>,
    source: String,
    debut_ms: u64,
    duree_ms: u64,
    ffmpeg_path: Option<String>,
) -> Result<MemePrepare, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let gere = crate::managed_ffmpeg_path(&app).map(|p| p.to_string_lossy().into_owned());
        let ffmpeg = crate::resolve_ffmpeg(ffmpeg_path.as_deref(), gere.as_deref());
        let chemin = crate::lecteur_video::ramener_en_local(&app, &source)?;
        preparer(&ffmpeg, &chemin, debut_ms, duree_ms)
    })
    .await
    .map_err(|e| format!("préparation interrompue : {e}"))?
}

fn preparer(ffmpeg: &str, chemin: &str, debut_ms: u64, duree_ms: u64) -> Result<MemePrepare, String> {
    let (_, _, duree_source) = crate::probe_video(ffmpeg, std::path::Path::new(chemin))
        .ok_or_else(|| "vidéo illisible, ou ffmpeg absent".to_string())?;
    let total_ms = (duree_source * 1000.0) as u64;
    // Une image fixe ou une durée inconnue : on garde ce que l'utilisateur a
    // demandé, ffmpeg s'arrêtera de lui-même au bout du fichier.
    let debut_ms = if total_ms > 0 { debut_ms.min(total_ms.saturating_sub(100)) } else { debut_ms };
    let mut duree_ms = duree_ms.clamp(300, (DUREE_MAX_S * 1000.0) as u64);
    if total_ms > 0 {
        duree_ms = duree_ms.min(total_ms - debut_ms).max(100);
    }
    let (debut, duree) = (
        format!("{:.3}", debut_ms as f64 / 1000.0),
        format!("{:.3}", duree_ms as f64 / 1000.0),
    );
    let tampon = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dossier = crate::sion_media_dir();
    let lancer = |args: &[&str], sortie: &std::path::Path| -> bool {
        crate::hidden_command(ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &debut, "-i"])
            .arg(chemin)
            // La limite porte sur la sortie : l'entrée peut encore devoir
            // lire des paquets pour restituer les dernières images réordonnées.
            .args(["-t", &duree])
            .args(args)
            .arg(sortie)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && sortie.metadata().map(|m| m.len() > 0).unwrap_or(false)
    };
    let poids = |p: &std::path::Path| p.metadata().map(|m| m.len()).unwrap_or(u64::MAX);
    let echelle = |cote: u32| {
        format!(
            "scale=w='min({cote},iw)':h='min({cote},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"
        )
    };

    let mut sortie: Option<(std::path::PathBuf, &str)> = None;
    if chemin.to_ascii_lowercase().ends_with(".gif") {
        let gif = dossier.join(format!("meme_{tampon:x}.gif"));
        let filtre = format!(
            "{},split[a][b];[a]palettegen=reserve_transparent=1:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:alpha_threshold=128",
            echelle(360)
        );
        if lancer(&["-vf", &filtre, "-loop", "0"], &gif) && poids(&gif) <= POIDS_MAX {
            sortie = Some((gif, "image/gif"));
        }
    }
    if sortie.is_none() {
        let mp4 = dossier.join(format!("meme_{tampon:x}.mp4"));
        // Du plus fin au plus compact : on garde la première passe qui tient
        // dans le poids.
        //
        // x264 est sous GPL : le ffmpeg livré avec l'installeur Windows — la
        // variante LGPL de BtbN — ne l'a pas. Il a en revanche OpenH264
        // (BSD) : le meme reste du H.264. `mpeg4` n'est plus que le dernier
        // recours d'un ffmpeg qui n'aurait ni l'un ni l'autre.
        let passes: [(u32, &[&str]); 6] = [
            (COTE_MAX_ENVOI, &["-c:v", "libx264", "-preset", "veryfast", "-crf", "26"]),
            (360, &["-c:v", "libx264", "-preset", "veryfast", "-crf", "32"]),
            (COTE_MAX_ENVOI, &["-c:v", "libopenh264", "-b:v", "1800k"]),
            (360, &["-c:v", "libopenh264", "-b:v", "900k"]),
            (COTE_MAX_ENVOI, &["-c:v", "mpeg4", "-q:v", "6"]),
            (360, &["-c:v", "mpeg4", "-q:v", "12"]),
        ];
        for (cote, video) in passes {
            let filtre = echelle(cote);
            let mut args: Vec<&str> = vec!["-vf", &filtre];
            args.extend_from_slice(video);
            args.extend_from_slice(&[
                "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-c:a", "aac", "-b:a", "96k",
                "-ac", "2", "-ar", "48000",
                "-fps_mode", "vfr",
            ]);
            if lancer(&args, &mp4) && poids(&mp4) <= POIDS_MAX {
                sortie = Some((mp4, "video/mp4"));
                break;
            }
        }
    }
    let (video, mime) = sortie.ok_or_else(|| {
        format!("impossible de ramener le meme sous {} Mo", POIDS_MAX / 1024 / 1024)
    })?;
    let (largeur, hauteur, duree_sortie) = crate::probe_video(ffmpeg, &video)
        .ok_or_else(|| "le meme préparé est illisible".to_string())?;

    // Aperçu animé des trois premières secondes, repli sur une image fixe.
    let webp = dossier.join(format!("meme_{tampon:x}_apercu.webp"));
    let jpg = dossier.join(format!("meme_{tampon:x}_apercu.jpg"));
    let apercu = if lancer(
        &[
            "-t", "3", "-vf", "fps=12,scale=w='min(220,iw)':h=-2:flags=lanczos", "-an", "-loop",
            "0", "-c:v", "libwebp", "-quality", "55",
        ],
        &webp,
    ) {
        Some((webp, "image/webp"))
    } else if lancer(&["-frames:v", "1", "-vf", "scale=w='min(220,iw)':h=-2", "-q:v", "4"], &jpg) {
        Some((jpg, "image/jpeg"))
    } else {
        None
    };

    Ok(MemePrepare {
        taille: poids(&video),
        video: video.to_string_lossy().into_owned(),
        mime: mime.to_string(),
        apercu_mime: apercu.as_ref().map(|(_, m)| m.to_string()),
        apercu: apercu.map(|(p, _)| p.to_string_lossy().into_owned()),
        largeur,
        hauteur,
        duree_ms: (duree_sortie * 1000.0) as u64,
    })
}

/// Ce que le découpeur doit savoir d'une source.
#[derive(serde::Serialize)]
pub struct MemeAnalyse {
    pub duree_ms: u64,
}

/// Nom de fichier unique dans le dossier média, même entre fils parallèles.
fn fichier_temporaire(suffixe: &str) -> std::path::PathBuf {
    static COMPTEUR: AtomicU64 = AtomicU64::new(0);
    let n = COMPTEUR.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    crate::sion_media_dir().join(format!("meme_{t:x}_{n}_{suffixe}"))
}

/// Les fichiers de préparation de la veille : personne ne les relira.
fn purger_anciens() {
    let Ok(entrees) = std::fs::read_dir(crate::sion_media_dir()) else { return };
    let limite = std::time::SystemTime::now() - Duration::from_secs(24 * 3600);
    for e in entrees.flatten() {
        let nom = e.file_name();
        if !nom.to_string_lossy().starts_with("meme_") {
            continue;
        }
        if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < limite) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn ffmpeg_ok(ffmpeg: &str, args: &[&str], sortie: &std::path::Path) -> bool {
    crate::hidden_command(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(sortie)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        && sortie.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

/// Durée d'une source, pour borner les curseurs du découpeur.
#[tauri::command]
pub async fn memeboard_analyser(
    app: tauri::AppHandle<crate::TauriRuntime>,
    source: String,
    ffmpeg_path: Option<String>,
) -> Result<MemeAnalyse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let gere = crate::managed_ffmpeg_path(&app).map(|p| p.to_string_lossy().into_owned());
        let ffmpeg = crate::resolve_ffmpeg(ffmpeg_path.as_deref(), gere.as_deref());
        let chemin = crate::lecteur_video::ramener_en_local(&app, &source)?;
        purger_anciens();
        let (_, _, duree) = crate::probe_video(&ffmpeg, std::path::Path::new(&chemin))
            .ok_or_else(|| "vidéo illisible, ou ffmpeg absent".to_string())?;
        Ok(MemeAnalyse {
            duree_ms: (duree.max(0.0) * 1000.0) as u64,
        })
    })
    .await
    .map_err(|e| format!("analyse interrompue : {e}"))?
}

/// L'image d'une source à un instant — celle que montre le découpeur sous le
/// curseur qu'on déplace. La vue web ne sait pas lire la vidéo elle-même.
#[tauri::command]
pub async fn memeboard_image(
    app: tauri::AppHandle<crate::TauriRuntime>,
    source: String,
    t_ms: u64,
    fin_ms: Option<u64>,
    ffmpeg_path: Option<String>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let gere = crate::managed_ffmpeg_path(&app).map(|p| p.to_string_lossy().into_owned());
        let ffmpeg = crate::resolve_ffmpeg(ffmpeg_path.as_deref(), gere.as_deref());
        let chemin = crate::lecteur_video::ramener_en_local(&app, &source)?;
        image_a(&ffmpeg, &chemin, t_ms, fin_ms)
    })
    .await
    .map_err(|e| format!("extraction interrompue : {e}"))?
}

fn image_a(ffmpeg: &str, chemin: &str, t_ms: u64, fin_ms: Option<u64>) -> Result<String, String> {
    let sortie = fichier_temporaire("image.jpg");
    let t = format!("{:.3}", t_ms as f64 / 1000.0);
    // Même recherche et même borne de sortie que l'encodage. Pour la fin,
    // garder la dernière image de l'extrait sélectionné (au plus dix secondes),
    // sans soustraire arbitrairement 40 ms à toutes les cadences.
    let limite = fin_ms.map(|fin| format!("{:.3}", fin.saturating_sub(t_ms).min(10_000) as f64 / 1000.0));
    let mut args = vec!["-ss", &t, "-i", chemin, "-vf", "scale=w='min(480,iw)':h=-2", "-q:v", "4", "-fps_mode", "passthrough"];
    if let Some(duree) = limite.as_deref() {
        args.extend_from_slice(&["-t", duree, "-update", "1"]);
    } else {
        args.extend_from_slice(&["-frames:v", "1"]);
    }
    if ffmpeg_ok(
        ffmpeg,
        &args,
        &sortie,
    ) {
        Ok(sortie.to_string_lossy().into_owned())
    } else {
        Err(format!("pas d'image à {t} s"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fait surgir un vrai meme à l'écran — pas un test, un outil de réglage.
    ///
    /// `SION_MEME_APERCU=video.mp4 cargo test -j4 --lib meme_pop::tests::apercu
    /// -- --ignored --nocapture`, sans le son.
    #[test]
    #[ignore]
    fn apercu() {
        let Ok(chemin) = std::env::var("SION_MEME_APERCU") else { return };
        crate::meme_overlay::Requete::prendre().unwrap().lire("ffmpeg", &chemin, Some("Picsou"), crate::cursor_overlay::font(), || false, |_| {})
            .expect("lecture du meme");
    }

    /// Source générée par ffmpeg : le test se passe de fichier, et s'efface
    /// là où ffmpeg manque.
    fn source_de_test(nom: &str, args: &[&str]) -> Option<String> {
        let chemin = std::env::temp_dir().join(nom);
        let ok = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(args)
            .arg(&chemin)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        ok.then(|| chemin.to_string_lossy().into_owned())
    }

    #[test]
    fn un_meme_est_coupe_a_dix_secondes_et_reste_leger() {
        let Some(source) = source_de_test(
            "sion-meme-source.mp4",
            &["-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30:duration=12",
              "-f", "lavfi", "-i", "sine=frequency=440:duration=12",
              "-shortest", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"],
        ) else {
            eprintln!("ffmpeg absent : test ignoré");
            return;
        };
        let p = preparer("ffmpeg", &source, 1_000, 60_000).expect("préparation");
        assert_eq!(p.mime, "video/mp4");
        assert!(p.duree_ms <= 10_100, "durée {}", p.duree_ms);
        assert!(p.duree_ms >= 9_500, "durée {}", p.duree_ms);
        assert!(p.largeur <= COTE_MAX_ENVOI && p.hauteur <= COTE_MAX_ENVOI);
        assert!(p.taille <= POIDS_MAX);
        assert!(p.apercu.is_some(), "aperçu manquant");
        for f in [Some(&p.video), p.apercu.as_ref()].into_iter().flatten() {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(source);
    }

    #[test]
    fn le_decoupeur_obtient_l_image_sous_le_curseur() {
        let Some(source) = source_de_test(
            "sion-meme-image.mp4",
            &["-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30:duration=4",
              "-c:v", "libx264", "-preset", "ultrafast"],
        ) else {
            eprintln!("ffmpeg absent : test ignoré");
            return;
        };
        let image = image_a("ffmpeg", &source, 2_500, None).expect("image à 2,5 s");
        assert!(std::fs::metadata(&image).map(|m| m.len() > 0).unwrap_or(false));
        let _ = std::fs::remove_file(image);
        let _ = std::fs::remove_file(source);
    }

    #[test]
    fn la_coupe_a_60_images_preserve_la_derniere_image_et_son_apercu() {
        let source = source_de_test(
            "sion-meme-coupe-60.mkv",
            &["-f", "lavfi", "-i", "color=c=red:s=32x32:r=60:d=2,drawbox=color=blue:t=fill:enable='gte(n,106)'",
              "-c:v", "ffv1"],
        ).expect("source à 60 images/s");
        let p = preparer("ffmpeg", &source, 517, 1_257).expect("coupe entre deux images");
        let pixels = |chemin: &str| {
            let sortie = crate::hidden_command("ffmpeg").args([
                "-hide_banner", "-loglevel", "error", "-i", chemin,
                "-an", "-vf", "scale=2:2", "-fps_mode", "passthrough", "-pix_fmt", "rgb24", "-f", "rawvideo", "-",
            ]).output().unwrap();
            assert!(sortie.status.success());
            sortie.stdout
        };
        let video = pixels(&p.video);
        // Matroska arrondit l'image 31 à 517 ms : elle fait donc partie de
        // la sélection, jusqu'à l'image 106 incluse.
        assert_eq!(video.len() / 12, 76, "la cadence originale doit être conservée");
        let derniere = &video[video.len()-12..];
        assert!(derniere[2] > 200 && derniere[0] < 30, "la dernière image bleue manque : {derniere:?}");
        let image = image_a("ffmpeg", &source, 517, Some(1_774)).unwrap();
        let apercu = pixels(&image);
        assert!(apercu[2] > 200 && apercu[0] < 30, "l'aperçu doit montrer la dernière image bleue : {apercu:?}");
        for f in [Some(&p.video), p.apercu.as_ref(), Some(&image), Some(&source)].into_iter().flatten() {
            let _ = std::fs::remove_file(f);
        }
    }

    #[test]
    fn un_gif_reste_un_gif_pour_garder_sa_transparence() {
        let Some(source) = source_de_test(
            "sion-meme-source.gif",
            &["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=10:duration=2"],
        ) else {
            eprintln!("ffmpeg absent : test ignoré");
            return;
        };
        let p = preparer("ffmpeg", &source, 0, 5_000).expect("préparation");
        assert_eq!(p.mime, "image/gif");
        for f in [Some(&p.video), p.apercu.as_ref()].into_iter().flatten() {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(source);
    }

    #[test]
    fn la_transparence_d_un_gif_est_premultipliee() {
        let image = image_depuis_rgba(&[200, 100, 50, 128], 1, 1).expect("image");
        let p = image.pixels()[0];
        assert_eq!(p.alpha(), 128);
        assert_eq!(p.red(), 100);
    }
}
