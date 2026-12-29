//! Matrix HTML (`org.matrix.custom.html`) to the markdown that `rich_text.rs`
//! renders.
//!
//! When `formatted_body` exists, it is what gets displayed; the raw text only
//! serves as a fallback, otherwise a message sent by Element (mention, code
//! block, quote, list) would show as raw text, with `@name` instead of the
//! badge.
//!
//! The conversion is deliberately limited to a subset of tags, plus the block
//! tags of the Matrix specification. Any other tag is unwrapped (its text
//! stays), `script`, `style`, `head` and `mx-reply` are removed. No HTML is
//! injected again: the result is markdown, parsed again by
//! `markdown::to_mdast`, so a hostile `formatted_body` cannot paint anything
//! but text.
//!
//! The `https://matrix.to/#/@user:server` links become
//! `[name](sion-mention:@user:server)`: `rich_text.rs` recognises this internal
//! scheme and paints a badge (`primary-container` background, bold name)
//! instead of a link.
use scraper::{Html, Node};

/// Internal scheme of a mention link. Never opened: it only marks the badge in
/// the markdown tree.
pub(crate) const MENTION_SCHEME: &str = "sion-mention:";

/// Tags whose whole content disappears (`mx-reply` is the fallback quote that
/// the specification asks not to render in the timeline).
const DROPPED: [&str; 8] = ["script", "style", "head", "title", "iframe", "object", "embed", "mx-reply"];

/// Converts a `formatted_body` into markdown. `None` when the HTML renders no
/// text (the markdown of `body` is then used).
pub(crate) fn formatted_markdown(html: &str) -> Option<String> {
    let document = Html::parse_fragment(html);
    let mut writer = Writer::default();
    writer.block(&document.tree.root());
    let mut out = writer.out;
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    let out = out.trim().to_owned();
    (!out.is_empty()).then_some(out)
}

/// Matrix identifier of a `matrix.to` mention link, with its percent-decoding
/// (`%40picsou%3Asion.test`). `None` for any other link.
pub(crate) fn mention_user(url: &str) -> Option<String> {
    let fragment = url
        .strip_prefix("https://matrix.to/#/")
        .or_else(|| url.strip_prefix("http://matrix.to/#/"))?
        .split('?')
        .next()?;
    let decoded = urlencoding::decode(fragment).ok()?;
    decoded.starts_with('@').then(|| decoded.into_owned())
}

#[derive(Default)]
struct Writer {
    out: String,
    /// In `<pre>`: the spaces and line breaks matter.
    pre: bool,
}

impl Writer {
    /// Separates two blocks with a blank line, without stacking the blanks.
    fn gap(&mut self) {
        let trimmed = self.out.trim_end_matches([' ', '\t']).len();
        self.out.truncate(trimmed);
        if self.out.is_empty() || self.out.ends_with("\n\n") {
            return;
        }
        if self.out.ends_with('\n') {
            self.out.push('\n');
        } else {
            self.out.push_str("\n\n");
        }
    }

    /// Starts a block on its own line without imposing a blank line: a nested
    /// list follows its text in the same item.
    fn line(&mut self) {
        if self.out.is_empty() || self.out.ends_with('\n') {
            return;
        }
        self.out.push('\n');
    }

    fn block(&mut self, node: &ego_tree::NodeRef<'_, Node>) {
        for child in node.children() {
            self.node(&child);
        }
    }

    fn node(&mut self, node: &ego_tree::NodeRef<'_, Node>) {
        match node.value() {
            Node::Text(text) => self.text(&text.text),
            Node::Comment(_) | Node::Doctype(_) | Node::ProcessingInstruction(_) => {}
            Node::Document | Node::Fragment => self.block(node),
            Node::Element(element) => {
                let name = element.name();
                if DROPPED.contains(&name) {
                    return;
                }
                match name {
                    "p" | "div" | "section" | "article" | "header" | "footer" | "figure"
                    | "figcaption" | "details" | "summary" | "dl" | "dt" | "dd" | "form"
                    | "fieldset" | "address" | "main" | "nav" | "aside" => {
                        self.gap();
                        self.block(node);
                        self.gap();
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        let level = name.as_bytes()[1] - b'0';
                        self.line();
                        self.out.push_str(&"#".repeat(level as usize));
                        self.out.push(' ');
                        self.inline(node);
                        self.gap();
                    }
                    "br" => {
                        if self.pre {
                            self.out.push('\n');
                        } else {
                            self.out.push_str("  \n");
                        }
                    }
                    "hr" => {
                        self.line();
                        self.out.push_str("---");
                        self.gap();
                    }
                    "pre" => self.code_block(node),
                    "blockquote" => {
                        self.line();
                        let mut inner = Writer { out: String::new(), pre: false };
                        inner.block(node);
                        let text = inner.out.trim();
                        for line in text.lines() {
                            self.out.push('>');
                            if !line.is_empty() {
                                self.out.push(' ');
                                self.out.push_str(line);
                            }
                            self.out.push('\n');
                        }
                        self.gap();
                    }
                    "ul" => self.list(node, false, 1),
                    "ol" => {
                        let start = element
                            .attr("start")
                            .and_then(|value| value.trim().parse::<u64>().ok())
                            .unwrap_or(1);
                        self.list(node, true, start);
                    }
                    "table" => self.table(node),
                    "img" => {
                        // GPUI cannot resolve an inline picture for an arbitrary
                        // `src` (`mxc://` or http). The text alternative stays.
                        let alt = element.attr("alt").unwrap_or_default().trim();
                        if !alt.is_empty() {
                            self.text(alt);
                        }
                    }
                    // Accepted tags, rendered as rich text.
                    "strong" | "b" => self.wrap(node, "**"),
                    "em" | "i" => self.wrap(node, "*"),
                    "del" | "s" | "strike" => self.wrap(node, "~~"),
                    "code" => self.inline_code(node),
                    "a" => self.link(node, element),
                    // `u`, `sup`, `sub`, `span` (`data-mx-color` colours, not
                    // painted), `font`…: text only.
                    _ => self.block_or_inline(node, name),
                }
            }
        }
    }

    /// Unknown tag: removed, its content is kept; an unknown `div` stays a
    /// block, the rest is written inline.
    fn block_or_inline(&mut self, node: &ego_tree::NodeRef<'_, Node>, name: &str) {
        let block = matches!(
            name,
            "tr" | "td" | "th" | "thead" | "tbody" | "li" | "html" | "body" | "center"
        );
        if block {
            self.block(node);
        } else {
            self.inline(node);
        }
    }

    fn inline(&mut self, node: &ego_tree::NodeRef<'_, Node>) {
        for child in node.children() {
            self.node(&child);
        }
    }

    fn text(&mut self, text: &str) {
        if self.pre {
            self.out.push_str(text);
            return;
        }
        let mut collapsed = String::with_capacity(text.len());
        let mut space = false;
        for ch in text.chars() {
            if ch.is_whitespace() {
                space = true;
                continue;
            }
            if space {
                collapsed.push(' ');
                space = false;
            }
            collapsed.push(ch);
        }
        if space {
            collapsed.push(' ');
        }
        // At the start of a block (or after a blank line), a leading space is
        // the formatting blank of the HTML, not content.
        let at_start = self.out.is_empty()
            || self.out.ends_with("\n\n")
            || self.out.ends_with("\n# ");
        let mut value = collapsed.as_str();
        if at_start {
            value = value.trim_start();
        }
        if self.out.ends_with(' ') && value.starts_with(' ') {
            value = value.trim_start();
        }
        self.out.push_str(&escape(value));
    }

    fn wrap(&mut self, node: &ego_tree::NodeRef<'_, Node>, mark: &str) {
        let before = self.out.len();
        self.out.push_str(mark);
        let inner_start = self.out.len();
        self.inline(node);
        let inner = self.out[inner_start..].trim().to_owned();
        if inner.is_empty() {
            self.out.truncate(before);
            return;
        }
        self.out.truncate(inner_start);
        self.out.push_str(&inner);
        self.out.push_str(mark);
    }

    fn inline_code(&mut self, node: &ego_tree::NodeRef<'_, Node>) {
        let value = plain_text(node);
        if value.trim().is_empty() {
            return;
        }
        let fence = "`".repeat(longest_run(&value, '`') + 1);
        let pad = value.starts_with('`') || value.ends_with('`') || value.starts_with(' ') || value.ends_with(' ');
        self.out.push_str(&fence);
        if pad {
            self.out.push(' ');
        }
        self.out.push_str(&value);
        if pad {
            self.out.push(' ');
        }
        self.out.push_str(&fence);
    }

    fn code_block(&mut self, node: &ego_tree::NodeRef<'_, Node>) {
        self.line();
        let mut language = String::new();
        let mut code = String::new();
        for child in node.children() {
            if let Node::Element(element) = child.value()
                && element.name() == "code" {
                    if let Some(class) = element.attr("class") {
                        language = class
                            .split_whitespace()
                            .find_map(|item| item.strip_prefix("language-"))
                            .unwrap_or_default()
                            .to_owned();
                    }
                    code = plain_text_pre(&child);
                    break;
                }
        }
        if code.is_empty() {
            code = plain_text_pre(node);
        }
        let code = code.trim_end_matches('\n');
        let fence = "`".repeat((longest_run(code, '`') + 1).max(3));
        self.out.push_str(&fence);
        self.out.push_str(&language);
        self.out.push('\n');
        self.out.push_str(code);
        if !code.is_empty() && !code.ends_with('\n') {
            self.out.push('\n');
        }
        self.out.push_str(&fence);
        self.gap();
    }

    fn link(&mut self, node: &ego_tree::NodeRef<'_, Node>, element: &scraper::node::Element) {
        let href = element.attr("href").map(str::trim).unwrap_or_default();
        let label = plain_text(node);
        let label = label.trim();
        if href.is_empty() {
            self.out.push_str(&escape(label));
            return;
        }
        if let Some(user) = mention_user(href) {
            let name = if label.is_empty() { user.as_str() } else { label };
            self.out.push('[');
            self.out.push_str(&escape(name));
            self.out.push_str("](");
            self.out.push_str(MENTION_SCHEME);
            self.out.push_str(&user);
            self.out.push(')');
            return;
        }
        if !(href.starts_with("https://") || href.starts_with("http://")) {
            // `javascript:`, `data:`…: never kept as a link.
            self.out.push_str(&escape(label));
            return;
        }
        let name = if label.is_empty() { href } else { label };
        self.out.push('[');
        self.out.push_str(&escape(name));
        self.out.push_str("](");
        self.out.push_str(&escape_url(href));
        self.out.push(')');
    }

    fn list(&mut self, node: &ego_tree::NodeRef<'_, Node>, ordered: bool, start: u64) {
        self.line();
        let mut index = 0;
        for item in node.children() {
            let Node::Element(element) = item.value() else {
                continue;
            };
            if element.name() != "li" {
                continue;
            }
            let mut inner = Writer { out: String::new(), pre: false };
            let mut first = true;
            for child in item.children() {
                let block = matches!(
                    child.value(),
                    Node::Element(element)
                        if matches!(
                            element.name(),
                            "p" | "div" | "ul" | "ol" | "pre" | "blockquote" | "table" | "hr"
                        )
                );
                if block && !first {
                    // A nested list sticks to the text of its item; a paragraph
                    // or a code block keeps a blank line.
                    let nested = matches!(
                        child.value(),
                        Node::Element(element) if matches!(element.name(), "ul" | "ol")
                    );
                    if nested {
                        inner.line();
                    } else {
                        inner.gap();
                    }
                }
                inner.node(&child);
                first = false;
            }
            let text = inner.out.trim();
            let marker = if ordered {
                format!("{}. ", start + index)
            } else {
                "- ".to_owned()
            };
            index += 1;
            for (line, content) in text.lines().enumerate() {
                if line == 0 {
                    self.out.push_str(&marker);
                } else if !content.is_empty() {
                    self.out.push_str("  ");
                }
                self.out.push_str(content);
                self.out.push('\n');
            }
            if text.is_empty() {
                self.out.push_str(marker.trim_end());
                self.out.push('\n');
            }
        }
        self.gap();
    }

    fn table(&mut self, node: &ego_tree::NodeRef<'_, Node>) {
        let mut rows: Vec<Vec<String>> = Vec::new();
        collect_rows(node, &mut rows);
        if rows.is_empty() {
            return;
        }
        self.line();
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        for (index, row) in rows.iter().enumerate() {
            self.out.push('|');
            for column in 0..width {
                self.out.push(' ');
                self.out.push_str(row.get(column).map(String::as_str).unwrap_or(""));
                self.out.push_str(" |");
            }
            self.out.push('\n');
            if index == 0 {
                self.out.push('|');
                for _ in 0..width {
                    self.out.push_str(" --- |");
                }
                self.out.push('\n');
            }
        }
        self.gap();
    }
}

fn collect_rows(node: &ego_tree::NodeRef<'_, Node>, rows: &mut Vec<Vec<String>>) {
    for child in node.children() {
        let Node::Element(element) = child.value() else {
            continue;
        };
        match element.name() {
            "tr" => {
                let mut row = Vec::new();
                for cell in child.children() {
                    if let Node::Element(element) = cell.value()
                        && matches!(element.name(), "td" | "th") {
                            let text = plain_text(&cell);
                            row.push(text.trim().replace('|', "\\|"));
                        }
                }
                if !row.is_empty() {
                    rows.push(row);
                }
            }
            "thead" | "tbody" | "table" => collect_rows(&child, rows),
            _ => {}
        }
    }
}

/// Raw text of a node, blanks compacted (displayed name of a mention).
fn plain_text(node: &ego_tree::NodeRef<'_, Node>) -> String {
    let mut out = String::new();
    collect_text(node, &mut out, false);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Raw text of a `<pre>`: spaces and line breaks kept.
fn plain_text_pre(node: &ego_tree::NodeRef<'_, Node>) -> String {
    let mut out = String::new();
    collect_text(node, &mut out, true);
    out
}

fn collect_text(node: &ego_tree::NodeRef<'_, Node>, out: &mut String, pre: bool) {
    for child in node.children() {
        match child.value() {
            Node::Text(text) => out.push_str(&text.text),
            Node::Element(element) if DROPPED.contains(&element.name()) => {}
            _ => collect_text(&child, out, pre),
        }
    }
    let _ = pre;
}

fn longest_run(text: &str, needle: char) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for ch in text.chars() {
        if ch == needle {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

/// Escapes the characters that markdown interprets. The source HTML is already
/// decoded (html5ever): a `*` of the message must stay an asterisk.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '>' | '~' | '|' | '#' | '&'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn escape_url(url: &str) -> String {
    url.replace('(', "%28").replace(')', "%29").replace(' ', "%20")
}

#[cfg(test)]
mod tests {
    use super::{MENTION_SCHEME, formatted_markdown, mention_user};

    #[test]
    fn element_mentions_become_pastille_links_and_formatting_survives() {
        let html = r#"<p>Bonjour <a href="https://matrix.to/#/@picsou:sion.test">picsou</a>, <strong>bravo</strong> pour le <em>travail</em> et le <code>code</code>.</p>"#;
        let markdown = formatted_markdown(html).unwrap();
        assert_eq!(
            markdown,
            format!(
                "Bonjour [picsou]({MENTION_SCHEME}@picsou:sion.test), **bravo** pour le *travail* et le `code`."
            )
        );
    }

    #[test]
    fn percent_encoded_mention_links_are_decoded() {
        let html = r#"<p><a href="https://matrix.to/#/%40picsou%3Asion.test">picsou</a> salut</p>"#;
        assert_eq!(
            formatted_markdown(html).unwrap(),
            format!("[picsou]({MENTION_SCHEME}@picsou:sion.test) salut")
        );
        assert_eq!(
            mention_user("https://matrix.to/#/%40a%3Ab.test?via=b.test").as_deref(),
            Some("@a:b.test")
        );
        assert!(mention_user("https://matrix.to/#/!room:b.test").is_none());
        assert!(mention_user("https://example.com/@a:b").is_none());
    }

    #[test]
    fn element_code_block_wins_over_the_plain_body() {
        // Element sends `body` as text and `formatted_body` as HTML: the text
        // body says "voici" while the block carries the real code.
        let html = "<p>voici :</p><pre><code class=\"language-python\">print(&quot;salut&quot;)\nif True:\n    pass\n</code></pre>";
        let markdown = formatted_markdown(html).unwrap();
        assert_eq!(markdown, "voici :\n\n```python\nprint(\"salut\")\nif True:\n    pass\n```");
    }

    #[test]
    fn quote_lists_and_headings_keep_their_blocks() {
        assert_eq!(
            formatted_markdown("<blockquote><p>citation</p></blockquote><p>réponse</p>").unwrap(),
            "> citation\n\nréponse"
        );
        assert_eq!(
            formatted_markdown("<ul><li>un</li><li>deux<ul><li>trois</li></ul></li></ul>").unwrap(),
            "- un\n- deux\n  - trois"
        );
        assert_eq!(
            formatted_markdown("<ol start=\"3\"><li>trois</li><li>quatre</li></ol>").unwrap(),
            "3. trois\n4. quatre"
        );
        assert_eq!(
            formatted_markdown("<h1>Titre</h1><p>suite</p>").unwrap(),
            "# Titre\n\nsuite"
        );
    }

    #[test]
    fn mx_reply_and_scripts_are_removed_with_their_content() {
        let html = r#"<mx-reply><blockquote><a href="https://matrix.to/#/@a:b.test">a</a> cité</blockquote></mx-reply><p>réponse</p>"#;
        assert_eq!(formatted_markdown(html).unwrap(), "réponse");
        assert_eq!(
            formatted_markdown("<script>alert(1)</script><style>p{color:red}</style><p>ok</p>")
                .unwrap(),
            "ok"
        );
        // Unknown tag: removed, its text is kept.
        assert_eq!(
            formatted_markdown("<p>a<blink>b</blink>c</p>").unwrap(),
            "abc"
        );
    }

    #[test]
    fn dangerous_links_stay_text_and_markdown_characters_are_escaped() {
        assert_eq!(
            formatted_markdown(r#"<p><a href="javascript:alert(1)">clic</a></p>"#).unwrap(),
            "clic"
        );
        assert_eq!(
            formatted_markdown("<p>a *b* [c](d) _e_ ~f~ &lt;g&gt; &amp; h</p>").unwrap(),
            "a \\*b\\* \\[c\\](d) \\_e\\_ \\~f\\~ \\<g\\> \\& h"
        );
        assert_eq!(
            formatted_markdown(r#"<p><a href="https://example.com/a(b)">lien</a></p>"#).unwrap(),
            "[lien](https://example.com/a%28b%29)"
        );
    }

    #[test]
    fn tauri_attributes_that_paint_nothing_keep_the_text() {
        assert_eq!(
            formatted_markdown(r##"<p><span data-mx-color="#ff0000">rouge</span> et <u>souligné</u></p>"##)
                .unwrap(),
            "rouge et souligné"
        );
        // `img`: no inline picture resolution in GPUI, the alt stays.
        assert_eq!(
            formatted_markdown(r#"<p><img src="mxc://sion.test/x" alt="photo"></p>"#).unwrap(),
            "photo"
        );
    }

    #[test]
    fn line_breaks_and_entities_are_html_not_text() {
        assert_eq!(formatted_markdown("<p>a<br>b<br/>c</p>").unwrap(), "a  \nb  \nc");
        assert_eq!(
            formatted_markdown("<p>1 &lt; 2 &amp;&amp; 3 &gt; 2</p>").unwrap(),
            "1 \\< 2 \\&\\& 3 \\> 2"
        );
    }

    #[test]
    fn empty_or_unreadable_html_falls_back_to_the_body() {
        assert!(formatted_markdown("").is_none());
        assert!(formatted_markdown("   \n ").is_none());
        assert!(formatted_markdown("<p> </p>").is_none());
        assert!(formatted_markdown("<mx-reply>x</mx-reply>").is_none());
        assert!(formatted_markdown("<script>x</script>").is_none());
        // Badly closed HTML: the parser closes it, the text stays.
        assert_eq!(formatted_markdown("<p>un <b>deux").unwrap(), "un **deux**");
    }

    #[test]
    fn tables_keep_cells_in_columns() {
        let html = r#"<table><thead><tr><th>Nom</th><th>Âge</th></tr></thead><tbody><tr><td>Ada</td><td>36</td></tr></tbody></table>"#;
        assert_eq!(
            formatted_markdown(html).unwrap(),
            "| Nom | Âge |\n| --- | --- |\n| Ada | 36 |"
        );
    }

    #[test]
    fn malformed_whitespace_inside_markup_does_not_leak_into_text() {
        let html = "<p>\n  Salut\n  <strong>toi</strong>\n  !\n</p>";
        assert_eq!(formatted_markdown(html).unwrap(), "Salut **toi** !");
    }
}
