//! Download of the link previews, shared by the APK and GPUI.
//!
//! No Tauri dependency here: both programs include this file through `#[path]`.
//! The request leaves from the user's machine, so the SSRF guard forbids local
//! or private targets: at each redirection (before following it) and at the DNS
//! resolution (a public name pointing to the local network is refused).
//! Pictures are returned by their URL (or turned into a data URI by the Tauri
//! caller, whose WebView is subject to COEP/CORS).
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

/// OpenGraph/oEmbed preview as published by the client.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LinkPreview {
    pub title: Option<String>,
    pub description: Option<String>,
    /// http(s) URL of the picture (the caller decides how to fetch it).
    pub image: Option<String>,
    pub site_name: Option<String>,
}

/// Tags read in an HTML page, before filtering the picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HtmlMetadata {
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub site_name: Option<String>,
}

static SHARED_HTTP_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
static FIXTURE_HTTP_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();

const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const MAX_REDIRECTS: usize = 10;

/// Base of any client that follows an address given by someone else (preview,
/// preview picture): each redirection is checked BEFORE being followed, and
/// names only resolve to public addresses. The caller must still check the
/// literal IP addresses of the first request (`validate_preview_url`).
pub fn public_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if let Err(error) = validate_preview_url(attempt.url().as_str()) {
                attempt.error(error)
            } else {
                attempt.follow()
            }
        }))
        .dns_resolver(PublicResolver)
}

fn build_client() -> Result<reqwest::Client, reqwest::Error> {
    public_client_builder()
        .timeout(Duration::from_secs(10))
        .cookie_store(true)
        .user_agent(USER_AGENT)
        .build()
}

/// Shared HTTP client: one construction per preview exhausted the connection
/// and TLS resources when a room was scrolled.
pub fn client() -> &'static reqwest::Client {
    SHARED_HTTP_CLIENT.get_or_init(|| {
        build_client().unwrap_or_else(|error| {
            log::error!("[Sion] Failed to build shared HTTP client: {error}");
            // Never a client without a guard: no redirection at all.
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .dns_resolver(PublicResolver)
                .build()
                .unwrap_or_default()
        })
    })
}

/// Client of the development preview mode (`allow_private`): the fixture server
/// listens on the loopback.
fn fixture_client() -> &'static reqwest::Client {
    FIXTURE_HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
            .user_agent(USER_AGENT)
            .build()
            .unwrap_or_default()
    })
}

/// Address that a request triggered by someone else's content must never
/// target: loopback, private networks, link-local, CGNAT, "this network",
/// including IPv4 inside IPv6 (`::ffff:192.168.1.1`).
pub fn is_forbidden_address(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_forbidden_address(std::net::IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

/// The public addresses of a resolution, or an error when none remains: a name
/// pointing to the local network never serves.
fn public_addresses(
    addresses: Vec<std::net::SocketAddr>,
) -> Result<Vec<std::net::SocketAddr>, String> {
    let public: Vec<_> = addresses
        .into_iter()
        .filter(|address| !is_forbidden_address(address.ip()))
        .collect();
    if public.is_empty() {
        Err("Adresse réseau privée interdite pour une prévisualisation".into())
    } else {
        Ok(public)
    }
}

/// DNS resolver that only returns public addresses. The connection is made to
/// these very addresses: a name cannot change its target between the check and
/// the request. The system resolution runs on its own thread (this module does
/// not depend on tokio, optional on the Tauri side).
struct PublicResolver;

impl reqwest::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Resolution::default()));
        let worker = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("sion-preview-dns".into())
            .spawn(move || {
                use std::net::ToSocketAddrs;
                let result = (host.as_str(), 0)
                    .to_socket_addrs()
                    .map(Iterator::collect)
                    .map_err(|error| error.to_string())
                    .and_then(public_addresses);
                let mut state = worker.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.result = Some(result);
                if let Some(waker) = state.waker.take() {
                    waker.wake();
                }
            });
        if let Err(error) = spawned {
            shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).result =
                Some(Err(error.to_string()));
        }
        Box::pin(PendingResolution(shared))
    }
}

#[derive(Default)]
struct Resolution {
    result: Option<Result<Vec<std::net::SocketAddr>, String>>,
    waker: Option<std::task::Waker>,
}

struct PendingResolution(std::sync::Arc<std::sync::Mutex<Resolution>>);

impl std::future::Future for PendingResolution {
    type Output = Result<reqwest::dns::Addrs, Box<dyn std::error::Error + Send + Sync>>;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.result.take() {
            Some(Ok(addresses)) => {
                std::task::Poll::Ready(Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs))
            }
            Some(Err(error)) => std::task::Poll::Ready(Err(error.into())),
            None => {
                state.waker = Some(cx.waker().clone());
                std::task::Poll::Pending
            }
        }
    }
}

/// SSRF guard of the previews: never a local or private target.
pub fn validate_preview_url(raw: &str) -> Result<(), String> {
    validate_preview_url_with(raw, false)
}

/// Variant reserved to the development preview mode (fixture server on the
/// loopback, enabled by an explicit environment variable). The release build
/// always refuses private addresses.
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
    // `host_str()` returns IPv6 literals in brackets: remove them before
    // parsing, or `[::1]` would pass the guard.
    let literal = host.trim_start_matches('[').trim_end_matches(']');
    if literal.parse::<std::net::IpAddr>().is_ok_and(is_forbidden_address) {
        return Err("Adresse réseau privée interdite pour une prévisualisation".into());
    }
    Ok(())
}

/// Previews a public URL. Validation errors are returned as they are. `allow_private`
/// is never true in a release build: callers keep it behind `cfg!(debug_assertions)`
/// and a dedicated environment variable.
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
    let client = if allow_private { fixture_client() } else { client() };

    // oEmbed first: YouTube and others block scraping.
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
    // The client already checks each redirection; the final address is checked
    // here too, as a last guard.
    validate_preview_url_with(resp.url().as_str(), allow_private).map_err(|error| {
        Box::new(std::io::Error::new(std::io::ErrorKind::InvalidInput, error))
            as Box<dyn std::error::Error>
    })?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}").into());
    }

    let bytes = resp.bytes().await?;
    // Limit of 512 KiB.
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

/// Extracts `og:*` (property or name), with `<title>` as a fallback. Pure
/// function: the HTML fixtures test it without network.
pub fn parse_og(html: &str) -> HtmlMetadata {
    // `scraper::Html` is not `Send`: it must not live across an `.await`.
    // Everything is synchronous here.
    let document = scraper::Html::parse_document(html);

    let og = |tag: &str| -> Option<String> {
        ["property", "name"].iter().find_map(|attr| {
            let selector = scraper::Selector::parse(&format!("meta[{attr}=\"{tag}\"]")).ok()?;
            let content = document.select(&selector).next()?.value().attr("content")?.trim();
            (!content.is_empty()).then(|| content.to_string())
        })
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

/// oEmbed endpoint known for this URL, if any.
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

/// Turns an oEmbed answer into a preview; `None` without a title or author.
/// Pure function, tested on a real payload.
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
        is_forbidden_address, oembed_endpoint, parse_og, parse_oembed, public_addresses,
        validate_preview_url, validate_preview_url_with, PublicResolver,
    };

    /// Waits for a future without a runtime: the resolution runs on its own
    /// thread.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        struct Unpark(std::thread::Thread);
        impl std::task::Wake for Unpark {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = std::task::Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
        let mut context = std::task::Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut context) {
                return output;
            }
            std::thread::park_timeout(std::time::Duration::from_millis(50));
        }
    }

    #[test]
    fn forbidden_addresses_include_mapped_and_shared_ranges() {
        for ip in [
            "127.0.0.1", "10.1.2.3", "172.31.0.1", "192.168.252.245", "169.254.169.254",
            "0.0.0.0", "0.1.2.3", "100.64.0.1", "100.127.255.254", "255.255.255.255",
            "::1", "::", "fd12::1", "fe80::1", "::ffff:127.0.0.1", "::ffff:192.168.1.1",
        ] {
            assert!(is_forbidden_address(ip.parse().unwrap()), "{ip} accepté");
        }
        for ip in ["8.8.8.8", "100.128.0.1", "2606:4700::1111", "::ffff:1.1.1.1"] {
            assert!(!is_forbidden_address(ip.parse().unwrap()), "{ip} refusé");
        }
        for url in ["http://[::ffff:127.0.0.1]/", "http://0.0.0.0/", "http://100.64.1.1/", "http://2130706433/"] {
            assert!(validate_preview_url(url).is_err(), "cible interdite acceptée : {url}");
        }
    }

    #[test]
    fn name_resolution_keeps_only_public_addresses() {
        let public: std::net::SocketAddr = "8.8.8.8:0".parse().unwrap();
        let private: std::net::SocketAddr = "192.168.1.1:0".parse().unwrap();
        assert_eq!(public_addresses(vec![private, public]), Ok(vec![public]));
        assert!(public_addresses(vec![private]).is_err());
        assert!(public_addresses(vec![]).is_err());
        use reqwest::dns::Resolve;
        let resolve = |host: &str| block_on(PublicResolver.resolve(host.parse().unwrap()));
        assert!(resolve("localhost").is_err(), "localhost se résout vers la boucle locale");
        assert_eq!(resolve("8.8.8.8").unwrap().collect::<Vec<_>>(), vec![public]);
    }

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
