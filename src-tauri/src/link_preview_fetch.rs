//! Chargement des aperçus de liens, partagé par le client Tauri et GPUI.
//!
//! Aucune dépendance Tauri ici : les deux binaires incluent ce fichier par
//! `#[path]`. La requête part de la machine de l'utilisateur ; la garde SSRF
//! interdit donc les cibles locales ou privées, y compris après redirection.
//! Les images sont renvoyées par leur URL (ou converties en data URI par
//! l'appelant Tauri, dont la WebView est soumise à COEP/CORS).
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

/// Aperçu OpenGraph/oEmbed tel que le client le publie.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LinkPreview {
    pub title: Option<String>,
    pub description: Option<String>,
    /// URL http(s) de l'image (l'appelant décide du transport).
    pub image: Option<String>,
    pub site_name: Option<String>,
}

/// Balises lues dans une page HTML, avant filtrage de l'image.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HtmlMetadata {
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub site_name: Option<String>,
}

static SHARED_HTTP_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();

fn build_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36")
        .build()
}

/// Client HTTP partagé : une construction par aperçu épuisait les ressources
/// de connexion/TLS quand un salon défilait.
pub fn client() -> &'static reqwest::Client {
    SHARED_HTTP_CLIENT.get_or_init(|| {
        build_client().unwrap_or_else(|error| {
            log::error!("[Sion] Failed to build shared HTTP client: {error}");
            reqwest::Client::new()
        })
    })
}

/// Garde SSRF des aperçus : jamais de cible locale ou privée.
pub fn validate_preview_url(raw: &str) -> Result<(), String> {
    validate_preview_url_with(raw, false)
}

/// Variante réservée au mode aperçu de développement (serveur de fixture sur
/// la boucle locale, activée par une variable d'environnement explicite). La
/// compilation de production refuse toujours les adresses privées.
pub fn validate_preview_url_with(raw: &str, allow_private: bool) -> Result<(), String> {
    let parsed =
        reqwest::Url::parse(raw).map_err(|_| "URL de prévisualisation invalide".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Seules les URLs HTTP(S) sont autorisées".into());
    }
    let host = parsed.host_str().ok_or("Hôte URL manquant")?;
    if allow_private {
        return Ok(());
    }
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
        return Err("Hôte local interdit pour une prévisualisation".into());
    }
    // `host_str()` rend les littéraux IPv6 entre crochets : les retirer avant
    // l'analyse, sinon `[::1]` passait la garde.
    let literal = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = literal.parse::<std::net::IpAddr>() {
        let private = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_unique_local()
                    || v6.is_unicast_link_local()
            }
        };
        if private {
            return Err("Adresse réseau privée interdite pour une prévisualisation".into());
        }
    }
    Ok(())
}

/// Télécharge l'image et la renvoie en data URI (client Tauri uniquement : la
/// WebView applique COEP/CORS aux images distantes).
pub async fn image_to_data_uri(
    client: &reqwest::Client,
    image_url: &str,
) -> Option<String> {
    validate_preview_url(image_url).ok()?;
    use base64::Engine;
    let resp = client.get(image_url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .to_string();
    let bytes = resp.bytes().await.ok()?;
    // Limite de 2 Mio, comme le client Tauri.
    if bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{};base64,{}", content_type, b64))
}

/// Aperçu d'une URL publique. Les erreurs de validation sont rendues telles
/// quelles ; les échecs réseau reprennent le message journalisé de Tauri.
pub async fn fetch_link_preview(url: &str) -> Result<LinkPreview, String> {
    fetch_link_preview_allowing_private(url, false).await
}

/// Comme [`fetch_link_preview`], avec l'exception du mode aperçu. `allow_private`
/// n'est jamais vrai dans un binaire de production : les appelants le gardent
/// derrière `cfg!(debug_assertions)` et une variable d'environnement dédiée.
pub async fn fetch_link_preview_allowing_private(
    url: &str,
    allow_private: bool,
) -> Result<LinkPreview, String> {
    validate_preview_url_with(url, allow_private)?;
    fetch_link_preview_inner(url, allow_private).await.map_err(|error| {
        let message = format!("[Sion] Link preview failed for {url}: {error}");
        log::warn!("{message}");
        message
    })
}

async fn fetch_link_preview_inner(
    url: &str,
    allow_private: bool,
) -> Result<LinkPreview, Box<dyn std::error::Error>> {
    let client = client();

    // oEmbed d'abord : YouTube & co. bloquent le scraping.
    if let Some(preview) = try_oembed(client, url, allow_private).await {
        return Ok(preview);
    }

    let resp = client
        .get(url)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await?;
    // Les redirections ne sont pas de confiance : une URL publique qui atterrit
    // sur une adresse locale est refusée avant lecture du corps.
    validate_preview_url_with(resp.url().as_str(), allow_private).map_err(|error| {
        Box::new(std::io::Error::new(std::io::ErrorKind::InvalidInput, error))
            as Box<dyn std::error::Error>
    })?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}").into());
    }

    let bytes = resp.bytes().await?;
    // Limite de 512 Kio, tronquée comme dans le client Tauri.
    let body = if bytes.len() > 512 * 1024 {
        String::from_utf8_lossy(&bytes[..512 * 1024]).into_owned()
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };

    let metadata = parse_og(&body);
    let image = metadata
        .image
        .filter(|image| validate_preview_url_with(image, allow_private).is_ok());

    Ok(LinkPreview {
        title: metadata.title,
        description: metadata.description,
        image,
        site_name: metadata.site_name,
    })
}

/// Extrait `og:*` (propriété ou nom), avec `<title>` en repli. Fonction pure :
/// les fixtures HTML la testent sans réseau.
pub fn parse_og(html: &str) -> HtmlMetadata {
    // `scraper::Html` n'est pas `Send` : il ne doit pas vivre au travers d'un
    // `.await`. Ici tout est synchrone.
    let document = scraper::Html::parse_document(html);

    let og = |tag: &str| -> Option<String> {
        for attr in &["property", "name"] {
            if let Ok(selector) =
                scraper::Selector::parse(&format!("meta[{}=\"{}\"]", attr, tag))
            {
                if let Some(element) = document.select(&selector).next() {
                    if let Some(content) = element.value().attr("content") {
                        let trimmed = content.trim();
                        if !trimmed.is_empty() {
                            return Some(trimmed.to_string());
                        }
                    }
                }
            }
        }
        None
    };

    let title = og("og:title").or_else(|| {
        let selector = scraper::Selector::parse("title").ok()?;
        let text: String = document.select(&selector).next()?.text().collect();
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    });

    HtmlMetadata {
        title,
        description: og("og:description").or_else(|| og("description")),
        image: og("og:image"),
        site_name: og("og:site_name"),
    }
}

/// Endpoint oEmbed connu pour cette URL, s'il y en a un.
pub fn oembed_endpoint(url: &str) -> Option<String> {
    let encoded = urlencoding::encode(url);
    if url.contains("youtube.com/") || url.contains("youtu.be/") {
        Some(format!(
            "https://www.youtube.com/oembed?url={}&format=json",
            encoded
        ))
    } else if url.contains("vimeo.com/") {
        Some(format!("https://vimeo.com/api/oembed.json?url={}", encoded))
    } else if url.contains("twitter.com/") || url.contains("x.com/") {
        Some(format!(
            "https://publish.twitter.com/oembed?url={}",
            encoded
        ))
    } else {
        None
    }
}

/// Convertit une réponse oEmbed en aperçu ; `None` si ni titre ni auteur.
/// Fonction pure, testée sur une charge réelle.
pub fn parse_oembed(json: &Value) -> Option<LinkPreview> {
    let title = json["title"].as_str().map(str::to_string);
    let author = json["author_name"].as_str().map(str::to_string);
    let site_name = json["provider_name"].as_str().map(str::to_string);
    let image = json["thumbnail_url"].as_str().map(str::to_string);
    if title.is_none() && author.is_none() {
        return None;
    }
    Some(LinkPreview {
        title,
        description: author,
        image,
        site_name,
    })
}

async fn try_oembed(
    client: &reqwest::Client,
    url: &str,
    allow_private: bool,
) -> Option<LinkPreview> {
    let oembed_url = oembed_endpoint(url)?;
    let resp = client.get(&oembed_url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let json: Value = resp.json().await.ok()?;
    let mut preview = parse_oembed(&json)?;
    preview.image = preview
        .image
        .filter(|image| validate_preview_url_with(image, allow_private).is_ok());
    Some(preview)
}

#[cfg(test)]
mod tests {
    use super::{
        oembed_endpoint, parse_og, parse_oembed, validate_preview_url,
        validate_preview_url_with,
    };

    #[test]
    fn ssrf_guard_refuses_local_and_private_targets() {
        for url in [
            "http://localhost/preview",
            "http://preview.localhost/",
            "http://machine.local/",
            "http://127.0.0.1:8080/",
            "http://10.0.0.7/",
            "http://172.16.4.2/",
            "http://192.168.1.10/",
            "http://169.254.169.254/latest/meta-data",
            "http://[::1]/",
            "http://[fd00::1]/",
            "http:///",
            "ftp://example.org/file",
            "file:///etc/passwd",
        ] {
            assert!(
                validate_preview_url(url).is_err(),
                "cible interdite acceptée : {url}"
            );
        }
        for url in ["https://example.org/page", "http://annohead.com/fr/"] {
            assert!(validate_preview_url(url).is_ok(), "URL publique refusée : {url}");
        }
    }

    #[test]
    fn the_preview_fixture_may_explicitly_allow_private_hosts() {
        assert!(validate_preview_url_with("http://127.0.0.1:8000/page", true).is_ok());
        assert!(validate_preview_url_with("http://127.0.0.1:8000/page", false).is_err());
        assert!(validate_preview_url_with("file:///tmp/page", true).is_err());
    }

    #[test]
    fn open_graph_tags_are_read_from_property_or_name() {
        let html = r#"<!doctype html><html><head>
            <meta property="og:title" content="  Tabulus × Bâtiments × Annohead  ">
            <meta name="og:description" content="Un bâtiment expliqué.">
            <meta property="og:image" content="https://annohead.com/images/tabulus.png">
            <meta property="og:site_name" content="Annohead">
            <title>ignoré</title>
        </head></html>"#;
        let metadata = parse_og(html);
        assert_eq!(metadata.title.as_deref(), Some("Tabulus × Bâtiments × Annohead"));
        assert_eq!(metadata.description.as_deref(), Some("Un bâtiment expliqué."));
        assert_eq!(
            metadata.image.as_deref(),
            Some("https://annohead.com/images/tabulus.png")
        );
        assert_eq!(metadata.site_name.as_deref(), Some("Annohead"));
    }

    #[test]
    fn the_title_element_is_the_fallback_and_empty_content_is_ignored() {
        let html = r#"<html><head>
            <meta property="og:title" content="   ">
            <meta name="og:description" content="">
            <title>  Titre de secours  </title>
        </head></html>"#;
        let metadata = parse_og(html);
        assert_eq!(metadata.title.as_deref(), Some("Titre de secours"));
        assert!(metadata.description.is_none());
        assert!(metadata.image.is_none());
    }

    #[test]
    fn oembed_payloads_map_title_author_provider_and_thumbnail() {
        let payload = serde_json::json!({
            "title": "Une vidéo",
            "author_name": "Camille",
            "provider_name": "YouTube",
            "thumbnail_url": "https://i.ytimg.com/vi/x/hqdefault.jpg"
        });
        let preview = parse_oembed(&payload).expect("aperçu oEmbed");
        assert_eq!(preview.title.as_deref(), Some("Une vidéo"));
        assert_eq!(preview.description.as_deref(), Some("Camille"));
        assert_eq!(preview.site_name.as_deref(), Some("YouTube"));
        assert_eq!(
            preview.image.as_deref(),
            Some("https://i.ytimg.com/vi/x/hqdefault.jpg")
        );
        assert!(parse_oembed(&serde_json::json!({"thumbnail_url":"https://example.org/a.png"})).is_none());
    }

    #[test]
    fn oembed_endpoints_are_only_offered_for_known_sites() {
        assert!(oembed_endpoint("https://www.youtube.com/watch?v=abc")
            .is_some_and(|url| url.starts_with("https://www.youtube.com/oembed?")));
        assert!(oembed_endpoint("https://vimeo.com/123").is_some());
        assert!(oembed_endpoint("https://x.com/sion/status/1").is_some());
        assert!(oembed_endpoint("https://example.org/page").is_none());
    }
}
