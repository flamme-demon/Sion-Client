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

/// What is asked of a media.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormatMedia {
    Original,
    /// 600×400 thumbnail of the server, for the thread.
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
                let format = match format {
                    FormatMedia::Original => MediaFormat::File,
                    FormatMedia::Vignette => MediaFormat::Thumbnail(MediaThumbnailSettings::new(uint!(600), uint!(400))),
                    FormatMedia::Avatar => MediaFormat::Thumbnail(MediaThumbnailSettings::with_method(Method::Crop, uint!(96), uint!(96))),
                };
                (MediaSource::Plain(OwnedMxcUri::from(m)), format)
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
