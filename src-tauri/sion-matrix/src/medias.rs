//! Media served to the interface by `sion-media://`: downloaded, and decrypted,
//! by Rust.
//!
//! Each media met while building the messages is stored in a registry under an
//! opaque key; the interface only receives `<préfixe><clé>`. The decryption
//! keys of an encrypted file therefore never leave Rust, and the download can
//! authenticate (an `<img src>` cannot send the header that authenticated media
//! require).
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::Mutex as VerrouAsync;

use matrix_sdk::media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings};
use matrix_sdk::ruma::events::room::{EncryptedFile, MediaSource};
use matrix_sdk::ruma::media::Method;
use matrix_sdk::ruma::{uint, OwnedMxcUri};
use matrix_sdk::Client;

use crate::gestion::{client_http, encoder_segment};
use crate::messages::SourceMedia;
use crate::{Erreur, Resultat};

/// Default prefix (Linux, macOS). On Windows and Android, Tauri serves custom
/// protocols as `http://<protocole>.localhost/`: the application then provides
/// its own.
pub const PREFIXE_PAR_DEFAUT: &str = "sion-media://localhost/";

/// MIME type from the first bytes. The `mimetype` announced by the sender is
/// not reliable, and a WebView refuses to play an `<audio>` or `<video>` served
/// without a type.
pub fn type_mime(octets: &[u8]) -> &'static str {
    let debut = |signature: &[u8]| octets.starts_with(signature);
    let a = |position: usize, signature: &[u8]| octets.get(position..position + signature.len()) == Some(signature);
    if debut(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if debut(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if debut(b"GIF87a") || debut(b"GIF89a") {
        "image/gif"
    } else if debut(b"RIFF") && a(8, b"WEBP") {
        "image/webp"
    } else if debut(b"RIFF") && a(8, b"WAVE") {
        "audio/wav"
    } else if a(4, b"ftypavif") || a(4, b"ftypavis") {
        "image/avif"
    } else if a(4, b"ftypM4A") {
        "audio/mp4"
    } else if a(4, b"ftyp") {
        "video/mp4"
    } else if debut(&[0x1A, 0x45, 0xDF, 0xA3]) {
        // Matroska: WebM (video or sound alone); the player decides.
        "video/webm"
    } else if debut(b"OggS") {
        "audio/ogg"
    } else if debut(b"fLaC") {
        "audio/flac"
    } else if debut(b"ID3") || (octets.len() > 1 && octets[0] == 0xFF && octets[1] & 0xE0 == 0xE0) {
        "audio/mpeg"
    } else if debut(b"%PDF") {
        "application/pdf"
    } else {
        "application/octet-stream"
    }
}

/// Byte range requested by an HTTP `Range` header (`bytes=a-b`, `bytes=a-`,
/// `bytes=-n`), bounds included, limited to `morceau_max` bytes: the video
/// player asks for the rest. `None` when the range cannot be satisfied (416
/// answer). Several ranges: only the first one counts.
pub fn plage_http(entete: &str, total: u64, morceau_max: u64) -> Option<(u64, u64)> {
    let spec = entete.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (debut, fin) = spec.split_once('-')?;
    if total == 0 {
        return None;
    }
    let (debut, fin) = match (debut.trim(), fin.trim()) {
        ("", "") => return None,
        // The last n bytes.
        ("", n) => {
            let n: u64 = n.parse().ok()?;
            if n == 0 {
                return None;
            }
            (total.saturating_sub(n), total - 1)
        }
        (a, "") => (a.parse().ok()?, total - 1),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(total - 1)),
    };
    if debut >= total || fin < debut {
        return None;
    }
    // `saturating_add`: an "unlimited" piece (u64::MAX, Android) would overflow.
    Some((debut, fin.min(debut.saturating_add(morceau_max.max(1) - 1))))
}

/// Bytes read at most to find the size of a JPEG: its EXIF block (a thumbnail
/// included), its colour profile and the extras of the phone come before it.
const DEBUT_PHOTO_MAX: usize = 256 * 1024;
/// Above, the interface refuses to decode the original: the server thumbnail,
/// even lying on its side, is better than nothing.
const COTE_PHOTO_MAX: u32 = 8192;
const PIXELS_PHOTO_MAX: u64 = 40_000_000;

/// Is this photo stored turned, with an EXIF tag that tells how to put it
/// upright? `None`: more bytes are needed. Only the JPEG files are concerned,
/// the format of the phones.
fn photo_tournee(debut: &[u8]) -> Option<bool> {
    if debut.len() < 2 {
        return None;
    }
    if !debut.starts_with(&[0xFF, 0xD8]) {
        return Some(false);
    }
    let mut tournee = false;
    let mut position = 2;
    loop {
        let entete = debut.get(position..position + 4)?;
        let (marqueur, longueur) = (entete[1], usize::from(u16::from_be_bytes([entete[2], entete[3]])));
        // Damaged file, or picture data reached without a size.
        if entete[0] != 0xFF || longueur < 2 || matches!(marqueur, 0xD9 | 0xDA) {
            return Some(false);
        }
        let segment = debut.get(position + 4..position + 2 + longueur)?;
        match marqueur {
            0xE1 if segment.starts_with(b"Exif\0\0") => {
                if !matches!(orientation_exif(&segment[6..]), Some(2..=8)) {
                    return Some(false);
                }
                tournee = true;
            }
            // SOF: precision, height, width (C4, C8 and CC are not sizes).
            0xC0..=0xCF if !matches!(marqueur, 0xC4 | 0xC8 | 0xCC) => {
                let Some(&[h1, h2, l1, l2]) = segment.get(1..5) else { return Some(false) };
                let (hauteur, largeur) = (u32::from(u16::from_be_bytes([h1, h2])), u32::from(u16::from_be_bytes([l1, l2])));
                return Some(
                    tournee
                        && hauteur.max(largeur) <= COTE_PHOTO_MAX
                        && u64::from(hauteur) * u64::from(largeur) <= PIXELS_PHOTO_MAX,
                );
            }
            _ => {}
        }
        position += 2 + longueur;
    }
}

/// Orientation tag (0x0112) of an EXIF block, read in its first directory.
fn orientation_exif(tiff: &[u8]) -> Option<u16> {
    let petit_boutiste = match tiff.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let lire = |position: usize| {
        let o = tiff.get(position..position.checked_add(2)?)?;
        Some(if petit_boutiste { u16::from_le_bytes([o[0], o[1]]) } else { u16::from_be_bytes([o[0], o[1]]) })
    };
    let (a, b) = (usize::from(lire(4)?), usize::from(lire(6)?));
    // The directory of a JPEG is within its 64 KiB segment.
    let repertoire = if petit_boutiste { (b == 0).then_some(a)? } else { (a == 0).then_some(b)? };
    let entrees = usize::from(lire(repertoire)?);
    (0..entrees)
        .map(|i| repertoire + 2 + 12 * i)
        .find(|&entree| lire(entree) == Some(0x0112))
        .and_then(|entree| lire(entree + 8))
}

/// Same question for a media of the server, answered from the start of the
/// file: the download stops there. The answer never changes, it is kept with
/// the session.
async fn photo_du_serveur_tournee(client: &Client, mxc: &OwnedMxcUri) -> Resultat<bool> {
    let cle = format!("sion.photo-tournee.{mxc}");
    let magasin = client.state_store();
    if let Some(connue) = magasin.get_custom_value(cle.as_bytes()).await.map_err(|e| Erreur::Autre(e.to_string()))? {
        return Ok(connue == [1]);
    }
    let (serveur, id) = mxc.parts().map_err(|e| Erreur::Autre(e.to_string()))?;
    let url = format!(
        "{}/_matrix/client/v1/media/download/{}/{}",
        client.homeserver().as_str().trim_end_matches('/'),
        encoder_segment(serveur.as_str()),
        encoder_segment(id),
    );
    let demander = || {
        let mut requete = client_http()
            .get(&url)
            .timeout(Duration::from_secs(10))
            // Ignored by many servers, hence the reading piece by piece.
            .header("Range", format!("bytes=0-{}", DEBUT_PHOTO_MAX - 1));
        if let Some(jeton) = client.access_token() {
            requete = requete.bearer_auth(jeton);
        }
        requete.send()
    };
    let erreur = |e: matrix_sdk::reqwest::Error| Erreur::Autre(e.to_string());
    let mut reponse = demander().await.map_err(erreur)?;
    // Expired OAuth token: same rule as `http_session`.
    if reponse.status().as_u16() == 401 && client.oauth().client_id().is_some() {
        client.refresh_access_token().await.map_err(|e| Erreur::Autre(e.to_string()))?;
        reponse = demander().await.map_err(erreur)?;
    }
    if !reponse.status().is_success() {
        return Err(Erreur::Autre(format!("début du média refusé ({})", reponse.status())));
    }
    let mut debut = Vec::new();
    let tournee = loop {
        if let Some(tournee) = photo_tournee(&debut) {
            break tournee;
        }
        match reponse.chunk().await.map_err(erreur)? {
            Some(morceau) if debut.len() < DEBUT_PHOTO_MAX => debut.extend_from_slice(&morceau),
            _ => break false,
        }
    };
    magasin
        .set_custom_value_no_read(cle.as_bytes(), vec![u8::from(tournee)])
        .await
        .map_err(|e| Erreur::Autre(e.to_string()))?;
    Ok(tournee)
}

/// What is asked of a media.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormatMedia {
    Original,
    /// 600×400 thumbnail of the server, for the thread; the original for a
    /// photo stored turned (see `photo_tournee`).
    Vignette,
    /// 96×96 cropped thumbnail, for an avatar or the icon of a room.
    Avatar,
}

impl FormatMedia {
    /// Format asked by the query of a `sion-media` URL.
    pub fn depuis_requete(requete: Option<&str>) -> Self {
        let a = |cle: &str| requete.is_some_and(|q| q.split('&').any(|p| p == cle));
        if a("avatar=1") {
            Self::Avatar
        } else if a("vignette=1") {
            Self::Vignette
        } else {
            Self::Original
        }
    }
}

pub(crate) struct Medias {
    prefixe: String,
    sources: Mutex<HashMap<String, SourceMedia>>,
    telechargements: Telechargements,
}

type CleRequete = (String, FormatMedia);
#[derive(Default)]
struct Telechargements {
    verrous: Mutex<HashMap<CleRequete, Weak<VerrouAsync<()>>>>,
    echecs: Mutex<HashMap<CleRequete, (Instant, String)>>,
}
const FRAICHEUR_ECHEC: Duration = Duration::from_secs(30);
const ECHECS_MAX: usize = 256;

impl Telechargements {
    /// An avatar appears in several places. WebView retries have distinct URLs
    /// but ask for the same media: do not multiply the calls to the server when
    /// it refuses its thumbnail.
    async fn obtenir<F, Fut>(&self, cle: CleRequete, charger: F) -> Resultat<Vec<u8>>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Resultat<Vec<u8>>>,
    {
        let verrou = {
            let mut verrous = self.verrous.lock().unwrap();
            verrous.retain(|_, v| v.strong_count() > 0);
            if let Some(verrou) = verrous.get(&cle).and_then(Weak::upgrade) {
                verrou
            } else {
                let verrou = Arc::new(VerrouAsync::new(()));
                verrous.insert(cle.clone(), Arc::downgrade(&verrou));
                verrou
            }
        };
        let _garde = verrou.lock().await;
        {
            let mut echecs = self.echecs.lock().unwrap();
            echecs.retain(|_, (date, _)| date.elapsed() < FRAICHEUR_ECHEC);
            if let Some((_, erreur)) = echecs.get(&cle) {
                return Err(Erreur::Autre(erreur.clone()));
            }
        }
        match charger().await {
            Ok(octets) => Ok(octets),
            Err(e) => {
                let erreur = e.to_string();
                log::warn!("[Sion][matrix] média {} ({:?}) indisponible : {erreur}", cle.0, cle.1);
                let mut echecs = self.echecs.lock().unwrap();
                if echecs.len() >= ECHECS_MAX {
                    let plus_ancien = echecs.iter().min_by_key(|(_, (date, _))| date).map(|(cle, _)| cle.clone());
                    if let Some(cle) = plus_ancien { echecs.remove(&cle); }
                }
                echecs.insert(cle, (Instant::now(), erreur));
                Err(e)
            }
        }
    }
}

/// Key of a media in its URL. Unencrypted (`mxc://`): the address itself,
/// encoded (`m…`), which the core reads without the registry, so that a URL
/// kept from a previous start (saved identifiers, thread cache) works before
/// the core has registered it again. Encrypted: a digest (16 hexadecimal
/// digits), since decryption keys have no place in a URL.
fn cle(source: &SourceMedia) -> String {
    use base64::Engine as _;
    match source {
        SourceMedia::Mxc(m) => format!("m{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(m)),
        SourceMedia::Chiffre(f) => {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            ("chiffre", f.to_string()).hash(&mut h);
            format!("{:016x}", h.finish())
        }
    }
}

/// Source of an unencrypted media key, without the registry.
fn source_sans_registre(cle: &str) -> Option<SourceMedia> {
    use base64::Engine as _;
    let octets = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(cle.strip_prefix('m')?).ok()?;
    let mxc = String::from_utf8(octets).ok().filter(|m| m.starts_with("mxc://"))?;
    Some(SourceMedia::Mxc(mxc))
}

/// Time given to an encrypted media not registered (again) yet: at startup, the
/// interface shows the thread cache before the core publishes the threads.
const ATTENTE_INSCRIPTION: std::time::Duration = std::time::Duration::from_secs(8);

impl Medias {
    pub fn nouveau(prefixe: impl Into<String>) -> Self {
        Self { prefixe: prefixe.into(), sources: Mutex::new(HashMap::new()), telechargements: Telechargements::default() }
    }

    /// `sion-media` URL of a media, `None` when the source cannot be used.
    pub fn url(&self, source: &SourceMedia, vignette: bool) -> Option<String> {
        self.url_format(source, if vignette { FormatMedia::Vignette } else { FormatMedia::Original })
    }

    /// `sion-media` URL of an avatar or room icon. These pictures go through
    /// the core like the others: the server refuses unauthenticated media, and
    /// an `<img>` cannot authenticate.
    pub fn url_avatar(&self, mxc: &str) -> Option<String> {
        self.url_format(&SourceMedia::Mxc(mxc.to_owned()), FormatMedia::Avatar)
    }

    pub fn url_format(&self, source: &SourceMedia, format: FormatMedia) -> Option<String> {
        let valide = match source {
            SourceMedia::Mxc(m) => m.starts_with("mxc://"),
            SourceMedia::Chiffre(f) => f.get("url").and_then(|u| u.as_str()).is_some_and(|u| u.starts_with("mxc://")),
        };
        if !valide {
            return None;
        }
        let cle = cle(source);
        self.sources.lock().unwrap().insert(cle.clone(), source.clone());
        let suffixe = match format {
            FormatMedia::Original => "",
            FormatMedia::Vignette => "?vignette=1",
            FormatMedia::Avatar => "?avatar=1",
        };
        Some(format!("{}{cle}{suffixe}", self.prefixe))
    }

    /// Content of a media of the registry. The thumbnail (600×400) only exists
    /// for an unencrypted media: the server cannot resize what it cannot read.
    fn inscrite(&self, cle: &str) -> Option<SourceMedia> {
        self.sources.lock().unwrap().get(cle).cloned()
    }

    async fn source(&self, cle: &str) -> Resultat<SourceMedia> {
        if let Some(s) = self.inscrite(cle).or_else(|| source_sans_registre(cle)) {
            return Ok(s);
        }
        let limite = tokio::time::Instant::now() + ATTENTE_INSCRIPTION;
        while tokio::time::Instant::now() < limite {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if let Some(s) = self.inscrite(cle) {
                return Ok(s);
            }
        }
        Err(Erreur::Autre(format!("média inconnu : {cle}")))
    }

    pub async fn contenu(&self, client: &Client, cle: &str, format: FormatMedia) -> Resultat<Vec<u8>> {
        let source = self.source(cle).await?;
        self.telechargements.obtenir((cle.to_owned(), format), || Self::telecharger(client, source, format)).await
    }

    async fn telecharger(client: &Client, source: SourceMedia, format: FormatMedia) -> Resultat<Vec<u8>> {
        let (source, format) = match source {
            SourceMedia::Mxc(m) => {
                let m = OwnedMxcUri::from(m);
                // The server makes its thumbnails without reading the EXIF tag,
                // and the thumbnail no longer has it: nothing tells any more
                // that it lies on its side. The original keeps its tag, and the
                // interface puts it upright.
                let tournee = format == FormatMedia::Vignette
                    && photo_du_serveur_tournee(client, &m).await.unwrap_or_else(|e| {
                        log::debug!("[Sion][matrix] orientation de {m} inconnue : {e}");
                        false
                    });
                let format = match format {
                    FormatMedia::Original => MediaFormat::File,
                    FormatMedia::Vignette if tournee => MediaFormat::File,
                    FormatMedia::Vignette => MediaFormat::Thumbnail(MediaThumbnailSettings::new(uint!(600), uint!(400))),
                    FormatMedia::Avatar => MediaFormat::Thumbnail(MediaThumbnailSettings::with_method(Method::Crop, uint!(96), uint!(96))),
                };
                (MediaSource::Plain(m), format)
            }
            SourceMedia::Chiffre(f) => {
                let fichier: EncryptedFile = serde_json::from_value(f)?;
                (MediaSource::Encrypted(Box::new(fichier)), MediaFormat::File)
            }
        };
        Ok(client
            .media()
            .get_media_content(&MediaRequestParameters { source, format }, true)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn un_media_indisponible_ne_relance_pas_les_requetes_concurrentes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache = super::Telechargements::default();
        let appels = AtomicUsize::new(0);
        let cle = ("avatar".to_owned(), super::FormatMedia::Avatar);
        let charger = || async {
            appels.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            Err(super::Erreur::Autre("miniature distante indisponible".into()))
        };
        let (a, b, c) = tokio::join!(cache.obtenir(cle.clone(), charger), cache.obtenir(cle.clone(), charger), cache.obtenir(cle.clone(), charger));
        for resultat in [a, b, c] { assert_eq!(resultat.unwrap_err().to_string(), "miniature distante indisponible"); }
        assert_eq!(appels.load(Ordering::SeqCst), 1);
        // The original stays reachable even when its thumbnail fails.
        assert_eq!(cache.obtenir((cle.0.clone(), super::FormatMedia::Original), || async { Ok(vec![1, 2]) }).await.unwrap(), vec![1, 2]);
        // After the delay, the download can work again.
        cache.echecs.lock().unwrap().get_mut(&cle).unwrap().0 = std::time::Instant::now() - super::FRAICHEUR_ECHEC;
        assert_eq!(cache.obtenir(cle.clone(), || async { Ok(vec![3]) }).await.unwrap(), vec![3]);
        assert!(cache.echecs.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn les_echecs_et_les_verrous_ne_saccumulent_pas_sans_limite() {
        let cache = super::Telechargements::default();
        for i in 0..super::ECHECS_MAX + 10 {
            let _ = cache.obtenir((i.to_string(), super::FormatMedia::Avatar), || async {
                Err(super::Erreur::Autre("indisponible".into()))
            }).await;
        }
        assert_eq!(cache.echecs.lock().unwrap().len(), super::ECHECS_MAX);
        assert_eq!(cache.verrous.lock().unwrap().len(), 1);
    }

    #[test]
    fn plages_http() {
        assert_eq!(plage_http("bytes=0-", 1000, 10_000), Some((0, 999)));
        assert_eq!(plage_http("bytes=100-199", 1000, 10_000), Some((100, 199)));
        assert_eq!(plage_http("bytes=900-5000", 1000, 10_000), Some((900, 999)));
        assert_eq!(plage_http("bytes=-100", 1000, 10_000), Some((900, 999)));
        // Limited: the player asks for the rest.
        assert_eq!(plage_http("bytes=0-", 1000, 256), Some((0, 255)));
        assert_eq!(plage_http("bytes=0-1,5-9", 1000, 10_000), Some((0, 1)));
        assert_eq!(plage_http("bytes=1000-", 1000, 10_000), None);
        assert_eq!(plage_http("bytes=5-2", 1000, 10_000), None);
        assert_eq!(plage_http("octets=0-", 1000, 10_000), None);
        assert_eq!(plage_http("bytes=0-", 0, 10_000), None);
        // Unlimited piece (Android): no overflow.
        assert_eq!(plage_http("bytes=500-", 1000, u64::MAX), Some((500, 999)));
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn media_en_clair_retrouve_sans_registre() {
        // URL of a previous start: this registry does not know it.
        let url = Medias::nouveau(PREFIXE_PAR_DEFAUT).url_avatar("mxc://sionchat.fr/AbC-d_e").unwrap();
        let cle = url.strip_prefix(PREFIXE_PAR_DEFAUT).unwrap().split('?').next().unwrap();
        assert!(cle.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "{cle}");
        assert!(matches!(source_sans_registre(cle), Some(SourceMedia::Mxc(m)) if m == "mxc://sionchat.fr/AbC-d_e"));
        // A digest (encrypted media) or anything else cannot be guessed.
        assert!(source_sans_registre("0123456789abcdef").is_none());
        assert!(source_sans_registre("m%%%").is_none());
        let pas_mxc = format!("m{}", {
            use base64::Engine as _;
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("https://ailleurs/x")
        });
        assert!(source_sans_registre(&pas_mxc).is_none(), "seulement une adresse mxc://");
    }

    #[test]
    fn meme_source_meme_url_et_la_cle_ne_fuit_pas() {
        let m = Medias::nouveau(PREFIXE_PAR_DEFAUT);
        let chiffre = SourceMedia::Chiffre(json!({ "url": "mxc://hs/a", "key": { "k": "SECRET" }, "iv": "x" }));
        let a = m.url(&chiffre, false).unwrap();
        assert_eq!(a, m.url(&chiffre, false).unwrap());
        assert!(a.starts_with("sion-media://localhost/") && !a.contains("SECRET"));
    }

    /// Start of a JPEG: EXIF block (either byte order) then size.
    fn jpeg(orientation: Option<u16>, petit_boutiste: bool, largeur: u16, hauteur: u16) -> Vec<u8> {
        let mut o = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2];
        if let Some(orientation) = orientation {
            let deux = |v: u16| if petit_boutiste { v.to_le_bytes() } else { v.to_be_bytes() };
            let quatre = |v: u32| if petit_boutiste { v.to_le_bytes() } else { v.to_be_bytes() };
            let mut tiff = if petit_boutiste { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
            tiff.extend(quatre(8));
            tiff.extend(deux(2));
            for (tag, valeur) in [(0x0100u16, 4000u16), (0x0112, orientation)] {
                tiff.extend(deux(tag));
                tiff.extend(deux(3));
                tiff.extend(quatre(1));
                tiff.extend(deux(valeur));
                tiff.extend([0, 0]);
            }
            tiff.extend(quatre(0));
            o.extend([0xFF, 0xE1]);
            o.extend((tiff.len() as u16 + 8).to_be_bytes());
            o.extend(b"Exif\0\0");
            o.extend(tiff);
        }
        o.extend([0xFF, 0xC0, 0, 11, 8]);
        o.extend(hauteur.to_be_bytes());
        o.extend(largeur.to_be_bytes());
        o.extend([1, 1, 0x11, 0]);
        o
    }

    #[test]
    fn photo_tournee_reconnue_a_son_debut() {
        for petit_boutiste in [true, false] {
            for orientation in 2..=8 {
                assert_eq!(photo_tournee(&jpeg(Some(orientation), petit_boutiste, 4000, 1848)), Some(true));
            }
            for orientation in [0, 1, 9] {
                assert_eq!(photo_tournee(&jpeg(Some(orientation), petit_boutiste, 4000, 1848)), Some(false));
            }
        }
        assert_eq!(photo_tournee(&jpeg(None, true, 4000, 1848)), Some(false));
        // Too large to be decoded: the server thumbnail stays.
        assert_eq!(photo_tournee(&jpeg(Some(6), true, 8160, 6120)), Some(false));
        assert_eq!(photo_tournee(&jpeg(Some(6), true, 12000, 2000)), Some(false));
        // Other formats are settled by their first bytes.
        assert_eq!(photo_tournee(b"\x89PNG"), Some(false));
        assert_eq!(photo_tournee(b"GIF89a"), Some(false));
    }

    #[test]
    fn debut_de_photo_coupe_ou_abime() {
        let entier = jpeg(Some(6), false, 4000, 1848);
        // Cut anywhere before the size, it never gives a wrong answer.
        for fin in 0..entier.len() {
            assert_eq!(photo_tournee(&entier[..fin]), None, "{fin}");
        }
        for position in 2..entier.len() {
            for octet in [0, 0xFF] {
                let mut abime = entier.clone();
                abime[position] = octet;
                photo_tournee(&abime);
            }
        }
    }

    /// Fake server: a 4 MB photo on its side, an upright one, and thumbnails.
    /// Notes each request and the bytes really sent.
    async fn serveur_de_photos(ecoute: tokio::net::TcpListener, journal: Arc<Mutex<Vec<(String, bool, usize)>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut prise, _)) = ecoute.accept().await {
            let journal = journal.clone();
            tokio::spawn(async move {
                let mut requete = Vec::new();
                let mut tampon = [0; 4096];
                while !requete.windows(4).any(|f| f == b"\r\n\r\n") {
                    match prise.read(&mut tampon).await {
                        Ok(n) if n > 0 => requete.extend_from_slice(&tampon[..n]),
                        _ => return,
                    }
                }
                let requete = String::from_utf8_lossy(&requete).to_ascii_lowercase();
                assert!(requete.contains("authorization: bearer fictif"));
                let chemin = requete.split(' ').nth(1).unwrap().to_owned();
                let corps = if chemin.contains("/thumbnail/") {
                    b"vignette".to_vec()
                } else {
                    let mut photo = jpeg(Some(if chemin.contains("couchee") { 6 } else { 1 }), true, 4000, 1848);
                    photo.resize(4_000_000, 7);
                    photo
                };
                let entete = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", corps.len());
                let mut envoyes = 0;
                if prise.write_all(entete.as_bytes()).await.is_ok() {
                    for morceau in corps.chunks(16 * 1024) {
                        if prise.write_all(morceau).await.is_err() {
                            break;
                        }
                        envoyes += morceau.len();
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                }
                journal.lock().unwrap().push((chemin, requete.contains("\r\nrange: bytes=0-"), envoyes));
            });
        }
    }

    #[tokio::test]
    async fn une_photo_couchee_est_servie_par_son_original() {
        use matrix_sdk::authentication::matrix::MatrixSession;
        use matrix_sdk::ruma::{api::MatrixVersion, OwnedDeviceId, UserId};
        use matrix_sdk::{SessionMeta, SessionTokens};
        let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", ecoute.local_addr().unwrap());
        let journal = Arc::new(Mutex::new(Vec::new()));
        tokio::spawn(serveur_de_photos(ecoute, journal.clone()));
        let client = Client::builder().homeserver_url(url).server_versions([MatrixVersion::V1_11]).build().await.unwrap();
        client.restore_session(MatrixSession {
            meta: SessionMeta { user_id: UserId::parse("@moi:example.test").unwrap(), device_id: OwnedDeviceId::from("FICTIF") },
            tokens: SessionTokens { access_token: "fictif".into(), refresh_token: None },
        }).await.unwrap();
        let medias = Medias::nouveau(PREFIXE_PAR_DEFAUT);
        let cle_de = |mxc: &str| cle(&SourceMedia::Mxc(mxc.to_owned()));
        for _ in 0..2 {
            let couchee = medias.contenu(&client, &cle_de("mxc://hs/couchee"), FormatMedia::Vignette).await.unwrap();
            assert_eq!(photo_tournee(&couchee), Some(true), "l'original, avec son étiquette");
            let droite = medias.contenu(&client, &cle_de("mxc://hs/droite"), FormatMedia::Vignette).await.unwrap();
            assert_eq!(droite, b"vignette");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let journal = journal.lock().unwrap();
        let debuts: Vec<_> = journal.iter().filter(|(_, debut, _)| *debut).collect();
        assert_eq!(debuts.len(), 2, "une seule lecture du début par photo : {journal:?}");
        assert!(debuts.iter().all(|(_, _, envoyes)| *envoyes < 4_000_000), "lecture arrêtée au début : {journal:?}");
        assert!(!journal.iter().any(|(chemin, ..)| chemin.contains("/thumbnail/hs/couchee")));
    }

    #[test]
    fn types_reconnus() {
        assert_eq!(type_mime(b"\x89PNG\r\n\x1a\n...."), "image/png");
        assert_eq!(type_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), "image/jpeg");
        assert_eq!(type_mime(b"RIFF\0\0\0\0WEBPVP8 "), "image/webp");
        assert_eq!(type_mime(b"\0\0\0\x20ftypisom"), "video/mp4");
        assert_eq!(type_mime(&[0x1A, 0x45, 0xDF, 0xA3, 0x01]), "video/webm");
        assert_eq!(type_mime(b"ID3\x04"), "audio/mpeg");
        assert_eq!(type_mime(b"texte"), "application/octet-stream");
        assert_eq!(type_mime(b""), "application/octet-stream");
    }

    #[test]
    fn vignette_et_sources_invalides() {
        let m = Medias::nouveau("http://sion-media.localhost/");
        let u = m.url(&SourceMedia::Mxc("mxc://hs/b".into()), true).unwrap();
        assert!(u.starts_with("http://sion-media.localhost/") && u.ends_with("?vignette=1"));
        assert_eq!(m.url(&SourceMedia::Mxc("https://ailleurs/b".into()), false), None);
        assert_eq!(m.url(&SourceMedia::Chiffre(json!({ "key": {} })), false), None);
        assert!(m.url_avatar("mxc://hs/a").unwrap().ends_with("?avatar=1"));
    }

    #[test]
    fn format_lu_dans_la_requete() {
        assert_eq!(FormatMedia::depuis_requete(Some("avatar=1")), FormatMedia::Avatar);
        assert_eq!(FormatMedia::depuis_requete(Some("x=2&vignette=1")), FormatMedia::Vignette);
        assert_eq!(FormatMedia::depuis_requete(None), FormatMedia::Original);
    }
}
