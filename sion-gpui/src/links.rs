//! Aperçus de liens : le serveur d'abord (`/_matrix/client/v1/media/preview_url`),
//! le téléchargement local en secours. Le client Tauri ne fait que le second ;
//! l'ordre serveur → client est un ajout volontaire du port GPUI (le serveur
//! voit le lien, l'appareil révèle l'IP de l'utilisateur au site).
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

/// Réglage « Source des aperçus », persisté en snake_case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewSourceSetting {
    /// Serveur puis appareil (défaut).
    ServerThenClient,
    /// Serveur uniquement : aucun téléchargement local.
    Server,
    /// Appareil uniquement, comme Tauri.
    Client,
}

impl Default for PreviewSourceSetting {
    fn default() -> Self {
        Self::ServerThenClient
    }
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

/// Plan effectif pour une URL : rien, ou l'ordre des sources à interroger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewPlan {
    None,
    Server,
    Client,
    ServerThenClient,
}

/// Décision pure : réglage principal, confidentialité des salons chiffrés,
/// puis source choisie. Un salon chiffré dont les aperçus sont interdits ne
/// produit **aucune** requête, ni serveur ni locale.
pub fn preview_source(prefs: &crate::config::Preferences, room_encrypted: bool) -> PreviewPlan {
    if !prefs.link_previews {
        return PreviewPlan::None;
    }
    if room_encrypted && !prefs.previews_in_encrypted_rooms {
        return PreviewPlan::None;
    }
    // Salon chiffré : l'URL ne part jamais au serveur Matrix (comme Element),
    // quelle que soit la source choisie ; seul ce poste visite le lien.
    if room_encrypted {
        return PreviewPlan::Client;
    }
    match prefs.preview_source {
        PreviewSourceSetting::ServerThenClient => PreviewPlan::ServerThenClient,
        PreviewSourceSetting::Server => PreviewPlan::Server,
        PreviewSourceSetting::Client => PreviewPlan::Client,
    }
}

/// Une réponse serveur jugée « pas d'aperçu » (vide, sans champ exploitable)
/// ne condamne pas le serveur : seul un refus explicite le désactive pour la
/// session. 403/404 et `M_FORBIDDEN`/`M_UNRECOGNIZED` sont ceux de
/// Continuwuity quand `preview_url` est coupé.
pub fn server_failure_disables(status: Option<u16>, message: &str) -> bool {
    matches!(status, Some(403 | 404))
        || message.contains("M_FORBIDDEN")
        || message.contains("M_UNRECOGNIZED")
}

/// Mémoire de session : le serveur a refusé les aperçus. Réarmée à la
/// connexion/reprise (voir `Action::Login`/`Action::Restore`).
#[derive(Debug, Default)]
pub struct ServerPreviewStatus {
    unavailable: AtomicBool,
    logged: AtomicBool,
}

impl ServerPreviewStatus {
    pub fn unavailable(&self) -> bool {
        self.unavailable.load(Ordering::SeqCst)
    }
    /// Journalise une seule fois par session la disponibilité constatée.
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

/// Une carte d'aperçu n'existe que si un titre ou une description a été lu.
/// C'est la règle du client Tauri (`LinkPreview.tsx` : `data.title ||
/// data.description`) ; une page sans OpenGraph renvoie un aperçu aux champs
/// vides, et le port dessinait alors une capsule vide pleine largeur.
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

/// Lit la réponse OpenGraph du serveur (`og:title`…). Une image seule suffit :
/// le repli client ne doit pas remplacer un aperçu serveur partiel utilisable.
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
        // Une page sans OpenGraph : champs vides, même avec un domaine ou une
        // image — Tauri ne peint pas de carte, le port ne doit pas laisser de
        // capsule vide.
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

        // Salon chiffré autorisé : toujours le client, jamais le serveur.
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
