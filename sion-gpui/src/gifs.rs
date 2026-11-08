//! The same Klipy search/renditions used by Tauri, enabled explicitly by the
//! user. Search tasks are owned and canceled by their native popover.
use crate::{backend::Backend, i18n::t};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Gif {
    pub id: String,
    pub url: String,
    pub preview: String,
    pub width: u32,
    pub height: u32,
}

const KEY: &str = match option_env!("SION_GPUI_KLIPY_KEY") {
    Some(key) => key,
    None => "",
};
const MAX_RESPONSE: usize = 2 * 1024 * 1024;

pub fn available() -> bool {
    !KEY.is_empty()
}

fn media_url(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let url = reqwest::Url::parse(text).ok()?;
    (url.scheme() == "https"
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| text.to_owned())
}

fn catalog(value: &Value) -> Result<Vec<Gif>, String> {
    let entries = value["data"]["data"]
        .as_array()
        .ok_or_else(|| t("gpui.gifLoadError").to_owned())?;
    Ok(entries
        .iter()
        .filter_map(|entry| {
            let files = &entry["file"];
            let full = [&files["hd"]["gif"], &files["md"]["gif"]]
                .into_iter()
                .find(|file| media_url(&file["url"]).is_some())?;
            let thumb = [&files["sm"]["gif"], &files["xs"]["gif"]]
                .into_iter()
                .find(|file| media_url(&file["url"]).is_some())?;
            Some(Gif {
                id: entry["id"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| entry["id"].to_string()),
                url: media_url(&full["url"])?,
                preview: media_url(&thumb["url"])?,
                width: thumb["width"]
                    .as_u64()
                    .and_then(|v| v.try_into().ok())
                    .unwrap_or(200),
                height: thumb["height"]
                    .as_u64()
                    .and_then(|v| v.try_into().ok())
                    .unwrap_or(150),
            })
        })
        .take(30)
        .collect())
}

pub async fn search(query: &str) -> Result<Vec<Gif>, String> {
    if !available() {
        return Err(t("gpui.gifNotConfigured").into());
    }
    fetch(search_url(KEY, query)?).await
}

fn search_url(key: &str, query: &str) -> Result<reqwest::Url, String> {
    let failed = || t("gpui.gifLoadError").to_owned();
    let mut url = reqwest::Url::parse("https://api.klipy.com/api/v1").map_err(|_| failed())?;
    url.path_segments_mut().map_err(|_| failed())?.extend([
        key,
        "gifs",
        if query.trim().is_empty() {
            "trending"
        } else {
            "search"
        },
    ]);
    url.query_pairs_mut()
        .append_pair("page", "1")
        .append_pair("per_page", "30");
    if !query.trim().is_empty() {
        url.query_pairs_mut().append_pair("q", query.trim());
    }
    Ok(url)
}

async fn fetch(url: reqwest::Url) -> Result<Vec<Gif>, String> {
    let failed = || t("gpui.gifLoadError").to_owned();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| failed())?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| failed())?
        .error_for_status()
        .map_err(|_| failed())?;
    if response.content_length().unwrap_or(0) > MAX_RESPONSE as u64 {
        return Err(failed());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| failed())? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(failed());
        }
        bytes.extend_from_slice(&chunk);
    }
    catalog(&serde_json::from_slice(&bytes).map_err(|_| failed())?)
}

impl Backend {
    pub async fn send_gif(&self, room: &str, url: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            media_url(&Value::String(url.into())).is_some(),
            t("gpui.gifSendError")
        );
        let bytes = tokio::time::timeout(Duration::from_secs(30), self.media(url))
            .await
            .map_err(|_| anyhow::anyhow!(t("gpui.gifSendError")))??;
        anyhow::ensure!(
            bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
            t("gpui.gifSendError")
        );
        self.core
            .envoyer_fichier(room, bytes, "GIF", "image/gif", Default::default())
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn query_encoding_and_http_failures_never_expose_the_quota_key() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let url = search_url("test-quota-key", " chat & chien ").unwrap();
        assert_eq!(url.path(), "/api/v1/test-quota-key/gifs/search");
        assert!(
            url.query_pairs()
                .any(|(k, v)| k == "q" && v == "chat & chien")
        );
        assert!(
            search_url("test-quota-key", "")
                .unwrap()
                .path()
                .ends_with("/gifs/trending")
        );
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (status, body, length, success) in [
            ("200 OK", r#"{"data":{"data":[]}}"#, 20, true),
            ("503 Service Unavailable", "unavailable", 11, false),
            ("200 OK", "", MAX_RESPONSE + 1, false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + Duration::from_secs(4);
                loop {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            stream
                                .set_read_timeout(Some(Duration::from_secs(2)))
                                .unwrap();
                            let _ = stream.read(&mut [0; 4096]);
                            let length = if success { body.len() } else { length };
                            let reply = format!(
                                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                            );
                            let _ = stream.write_all(reply.as_bytes());
                            break;
                        }
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && std::time::Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(10))
                        }
                        Err(e) => panic!("fixture HTTP: {e}"),
                    }
                }
            });
            let result = runtime.block_on(fetch(
                reqwest::Url::parse(&format!("http://{address}/test-quota-key")).unwrap(),
            ));
            server.join().unwrap();
            assert_eq!(result.is_ok(), success);
            if let Err(error) = result {
                assert!(!error.contains("test-quota-key") && !error.contains("127.0.0.1"));
            }
        }
    }

    #[test]
    fn reads_tauri_renditions_and_skips_missing_or_invalid_media() {
        let item = json!({"id":42,"file":{"hd":{"gif":{"url":"https://example.test/full.gif"}},"sm":{"gif":{"url":"https://example.test/small.gif","width":120,"height":90}}}});
        let mut missing = item.clone();
        missing["file"]["hd"] = Value::Null;
        let mut fallback = item.clone();
        fallback["id"] = json!("md");
        fallback["file"]["md"] = fallback["file"]["hd"].clone();
        fallback["file"]["hd"] = Value::Null;
        let mut invalid = item.clone();
        invalid["file"]["sm"]["gif"]["url"] = json!("file:///etc/passwd");
        let gifs = catalog(&json!({"data":{"data":[missing,item,fallback,invalid]}})).unwrap();
        assert_eq!(gifs.len(), 2);
        assert_eq!(gifs[0].id, "42");
        assert_eq!((gifs[0].width, gifs[0].height), (120, 90));
        assert_eq!(gifs[1].id, "md");
        assert!(catalog(&json!({"error":"unavailable"})).is_err());
        assert!(catalog(&json!({"data":{"data":[]}})).unwrap().is_empty());
    }
}
