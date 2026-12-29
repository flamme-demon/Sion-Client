//! Link previews: the server first (`/_matrix/client/v1/media/preview_url`), the
//! local download as a fallback. The server sees the link, whereas the device
//! would reveal the IP address of the user to the site.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub title: String,
    pub description: String,
    pub site: String,
    pub image: Option<String>,
}

/// "Source of the previews" setting, persisted in snake_case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum PreviewSourceSetting {
    /// Server then device (default).
    #[default]
    ServerThenClient,
    /// Server only: no local download.
    Server,
    /// Device only.
    Client,
}


impl PreviewSourceSetting {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "server_then_client" => Some(Self::ServerThenClient),
            "server" => Some(Self::Server),
            "client" => Some(Self::Client),
            _ => None,
        }
    }
}

/// Effective plan for a URL: nothing, or the order of the sources to ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewPlan {
    None,
    Server,
    Client,
    ServerThenClient,
}

/// Pure decision: main setting, privacy of the encrypted rooms, then chosen
/// source. An encrypted room whose previews are forbidden gives **no** request,
/// neither to the server nor locally.
pub fn preview_source(prefs: &crate::config::Preferences, room_encrypted: bool) -> PreviewPlan {
    if !prefs.link_previews {
        return PreviewPlan::None;
    }
    if room_encrypted && !prefs.previews_in_encrypted_rooms {
        return PreviewPlan::None;
    }
    // Encrypted room: the URL never goes to the Matrix server (like Element),
    // whatever the chosen source; only this computer visits the link.
    if room_encrypted {
        return PreviewPlan::Client;
    }
    match prefs.preview_source {
        PreviewSourceSetting::ServerThenClient => PreviewPlan::ServerThenClient,
        PreviewSourceSetting::Server => PreviewPlan::Server,
        PreviewSourceSetting::Client => PreviewPlan::Client,
    }
}

/// A server answer judged "no preview" (empty, without a usable field) does not
/// condemn the server: only an explicit refusal turns it off for the session.
/// 403/404 and `M_FORBIDDEN`/`M_UNRECOGNIZED` are those of Continuwuity when
/// `preview_url` is turned off.
pub fn server_failure_disables(status: Option<u16>, message: &str) -> bool {
    matches!(status, Some(403 | 404))
        || message.contains("M_FORBIDDEN")
        || message.contains("M_UNRECOGNIZED")
}

/// Session memory: the server refused the previews. Reset at sign-in/resumption
/// (see `Action::Login`/`Action::Restore`).
#[derive(Debug, Default)]
pub struct ServerPreviewStatus {
    unavailable: AtomicBool,
    logged: AtomicBool,
}

impl ServerPreviewStatus {
    pub fn unavailable(&self) -> bool {
        self.unavailable.load(Ordering::SeqCst)
    }
    /// Logs the observed availability only once per session.
    fn log_once(&self, available: bool) {
        if !self.logged.swap(true, Ordering::SeqCst) {
            log::info!("[Sion][liens] aperçus serveur disponibles={available}");
        }
    }
    pub fn note_available(&self) {
        self.log_once(true);
    }
    pub fn disable(&self) {
        self.unavailable.store(true, Ordering::SeqCst);
        self.log_once(false);
    }
    pub fn reset(&self) {
        self.unavailable.store(false, Ordering::SeqCst);
        self.logged.store(false, Ordering::SeqCst);
    }
}

impl From<crate::link_preview_fetch::LinkPreview> for Preview {
    fn from(preview: crate::link_preview_fetch::LinkPreview) -> Self {
        Self {
            title: preview.title.unwrap_or_default(),
            description: preview.description.unwrap_or_default(),
            site: preview.site_name.unwrap_or_default(),
            image: preview.image,
        }
    }
}

/// A preview card only exists when a title or a description was read. A page
/// without OpenGraph returns a preview with empty fields, which would draw an
/// empty capsule over the whole width.
pub fn preview_has_card(preview: &Preview) -> bool {
    !preview.title.trim().is_empty() || !preview.description.trim().is_empty()
}

pub fn first_url(text: &str) -> Option<String> {
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let index = [line.find("https://"), line.find("http://")]
            .into_iter()
            .flatten()
            .min();
        if let Some(i) = index {
            let raw = line[i..]
                .split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '`' | '"'))
                .next()?
                .trim_end_matches([')', ']', '.', ',', ';']);
            let url = reqwest::Url::parse(raw).ok()?;
            if url.host_str().is_some() && url.username().is_empty() && url.password().is_none() {
                return Some(url.into());
            }
        }
    }
    None
}

/// Reads the OpenGraph answer of the server (`og:title`…). A picture alone is
/// enough: the client fallback must not replace a partial but usable server
/// preview.
pub fn parse(value: &Value) -> Option<Preview> {
    let field = |key: &str, limit: usize| {
        value[key]
            .as_str()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(limit)
            .collect::<String>()
    };
    let title = field("og:title", 200);
    let description = field("og:description", 500);
    let image = value["og:image"]
        .as_str()
        .filter(|s| s.starts_with("mxc://"))
        .map(str::to_owned);
    if title.is_empty() && description.is_empty() && image.is_none() {
        return None;
    }
    Some(Preview {
        title,
        description,
        site: field("og:site_name", 80),
        image,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        parse, preview_has_card, preview_source, server_failure_disables, Preview, PreviewPlan,
        PreviewSourceSetting, ServerPreviewStatus,
    };
    use crate::config::Preferences;

    #[test]
    fn extracts_links_but_ignores_code_and_credential_urls() {
        assert_eq!(
            super::first_url(
                "```rust\nhttps://example.org/code\n```\n[lien](https://example.org/page)."
            ),
            Some("https://example.org/page".into())
        );
        assert!(super::first_url("https://secret:password@example.org/").is_none());
        assert!(super::first_url("aucun lien").is_none());
    }

    #[test]
    fn server_previews_need_a_title_description_or_mxc_image() {
        let complete = parse(&serde_json::json!({
            "og:title": "Exemple",
            "og:description": "Description",
            "og:site_name": "Exemple.org",
            "og:image": "mxc://example.org/abc"
        }))
        .expect("aperçu complet");
        assert_eq!(complete.title, "Exemple");
        assert_eq!(complete.site, "Exemple.org");
        assert!(complete.image.is_some());

        let image_only =
            parse(&serde_json::json!({"og:image": "mxc://example.org/abc"})).expect("image seule");
        assert!(image_only.title.is_empty());
        assert!(image_only.image.is_some());

        assert!(parse(&serde_json::json!({"og:image": "file:///private"})).is_none());
        assert!(parse(&serde_json::json!({})).is_none());
    }

    #[test]
    fn a_link_card_needs_a_title_or_a_description() {
        let preview = |title: &str, description: &str| Preview {
            title: title.into(),
            description: description.into(),
            site: "exemple.org".into(),
            image: Some("mxc://exemple.org/image".into()),
        };
        // A page without OpenGraph: empty fields, even with a domain or a
        // picture, so no card and no empty capsule.
        assert!(!preview_has_card(&preview("", "")));
        assert!(!preview_has_card(&preview("  ", "\n")));
        assert!(preview_has_card(&preview("Titre", "")));
        assert!(preview_has_card(&preview("", "Description")));
    }

    #[test]
    fn preview_source_respects_the_main_switch_and_encrypted_rooms() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.preview_source, PreviewSourceSetting::ServerThenClient);
        assert!(!prefs.previews_in_encrypted_rooms);
        assert_eq!(
            preview_source(&prefs, false),
            PreviewPlan::ServerThenClient
        );
        assert_eq!(preview_source(&prefs, true), PreviewPlan::None);

        // Allowed encrypted room: always the client, never the server.
        prefs.previews_in_encrypted_rooms = true;
        assert_eq!(preview_source(&prefs, true), PreviewPlan::Client);
        prefs.preview_source = PreviewSourceSetting::Server;
        assert_eq!(preview_source(&prefs, true), PreviewPlan::Client);
        assert_eq!(preview_source(&prefs, false), PreviewPlan::Server);
        prefs.preview_source = PreviewSourceSetting::Client;
        assert_eq!(preview_source(&prefs, true), PreviewPlan::Client);

        prefs.link_previews = false;
        assert_eq!(preview_source(&prefs, false), PreviewPlan::None);
    }

    #[test]
    fn only_an_explicit_server_refusal_disables_the_server_for_the_session() {
        assert!(server_failure_disables(Some(403), "[403 / M_FORBIDDEN]"));
        assert!(server_failure_disables(Some(404), "HTTP 404"));
        assert!(server_failure_disables(None, "[404 / M_UNRECOGNIZED]"));
        assert!(server_failure_disables(
            Some(500),
            "[500 / M_UNRECOGNIZED] endpoint disabled"
        ));
        assert!(!server_failure_disables(Some(500), "HTTP 500"));
        assert!(!server_failure_disables(None, "timeout"));
        assert!(!server_failure_disables(Some(200), ""));
    }

    #[test]
    fn the_server_memory_resets_on_reconnection() {
        let status = ServerPreviewStatus::default();
        assert!(!status.unavailable());
        status.disable();
        assert!(status.unavailable());
        status.reset();
        assert!(!status.unavailable());
    }
}
