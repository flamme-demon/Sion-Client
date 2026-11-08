//! Matrix URL previews: the homeserver performs the fetch. Rendering a message
//! never opens an arbitrary URL from the desktop process.
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Preview {
    pub title: String,
    pub description: String,
    pub site: String,
    pub image: Option<String>,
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
    if title.is_empty() && description.is_empty() {
        return None;
    }
    Some(Preview {
        title,
        description,
        site: field("og:site_name", 80),
        image: value["og:image"]
            .as_str()
            .filter(|s| s.starts_with("mxc://"))
            .map(str::to_owned),
    })
}
#[cfg(test)]
mod tests {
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
        let p = super::parse(
            &serde_json::json!({"og:title":"Exemple","og:image":"mxc://example.org/abc"}),
        )
        .unwrap();
        assert_eq!(p.title, "Exemple");
        assert!(p.image.is_some());
        assert!(super::parse(&serde_json::json!({"og:image":"file:///private"})).is_none());
    }
}
