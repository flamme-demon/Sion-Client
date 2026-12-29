//! Colours of the code blocks.
//!
//! Analysis taken from `gpui-component` 0.12 (`highlighter/syntect_backend.rs`,
//! Apache-2.0): same grammars (those of bat), same names, same colours. The
//! library keeps its grammars and their compiled regular expressions until the
//! closing, that is about 15 MB from the first displayed code block. Here they
//! are given back after a while without a new block; the blocks already seen
//! keep their colours, which take a few bytes.

use crate::sync_ext::LockExt;
use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use gpui::{App, HighlightStyle, SharedString};
use gpui_base::{TextViewDefaults, input::HighlightStyleResolver};
use gpui_component::highlighter::HighlightTheme;
use syntect::{
    parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};

/// Named passages of a block, in order and without overlap.
type Spans = Arc<[(Range<usize>, &'static str)]>;

/// Without a new block during this time, the grammars leave the memory. Reading
/// them again takes about a hundred milliseconds: long enough not to do it all
/// along a conversation where code is exchanged.
const IDLE: Duration = Duration::from_secs(300);
/// Blocks whose colours stay ready, the oldest leave first.
const KEPT_BLOCKS: usize = 128;

#[derive(Default)]
struct Grammars {
    set: Option<(Box<SyntaxSet>, Instant)>,
    known: VecDeque<(SharedString, SharedString, Spans)>,
}

static GRAMMARS: Mutex<Grammars> = Mutex::new(Grammars {
    set: None,
    known: VecDeque::new(),
});

fn grammars() -> MutexGuard<'static, Grammars> {
    GRAMMARS.lock_or_recover()
}

/// Plugs these colours into all the rich texts. To call again after each
/// `Theme::sync_base`, which installs the settings of the library again.
pub(super) fn install(theme: Arc<HighlightTheme>, cx: &mut App) {
    TextViewDefaults::global(cx)
        .with_code_block_highlighter(move |block| match block.lang() {
            Some(language) => {
                let code = block.code();
                let spans = spans(&language, &code);
                styles(&spans, code.len(), theme.as_ref())
            }
            None => Vec::new(),
        })
        .install(cx);
}

fn spans(language: &SharedString, code: &SharedString) -> Spans {
    let Some(tokens) = tokens(language) else {
        return Spans::default();
    };
    let mut grammars = grammars();
    if let Some((_, _, spans)) = grammars
        .known
        .iter()
        .find(|(known, text, _)| known == language && text == code)
    {
        return spans.clone();
    }
    if grammars.set.is_none() {
        release_when_idle();
    }
    let (set, used) = grammars
        .set
        .get_or_insert_with(|| (Box::new(two_face::syntax::extra_newlines()), Instant::now()));
    let spans: Spans = tokens
        .iter()
        .find_map(|token| set.find_syntax_by_token(token))
        .filter(|syntax| syntax.name != "Plain Text")
        .map(|syntax| parse(set, syntax, code).into())
        .unwrap_or_default();
    *used = Instant::now();
    if grammars.known.len() >= KEPT_BLOCKS {
        grammars.known.pop_front();
    }
    grammars
        .known
        .push_back((language.clone(), code.clone(), spans.clone()));
    spans
}

/// Gives the grammars back once things are quiet, then stops.
fn release_when_idle() {
    let watch = || {
        let mut wait = IDLE;
        while !wait.is_zero() {
            std::thread::sleep(wait);
            wait = release(Instant::now());
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("sion-code".into())
        .spawn(watch)
    {
        log::warn!("[code] grammaires gardées en mémoire : {error}");
    }
}

/// Time left to wait before giving them back; zero when it is done.
fn release(now: Instant) -> Duration {
    let mut grammars = grammars();
    if let Some((_, used)) = &grammars.set {
        let left = IDLE.saturating_sub(now.saturating_duration_since(*used));
        if !left.is_zero() {
            return left;
        }
    }
    let set = grammars.set.take();
    // The release happens outside the lock: the display may be waiting for it.
    drop(grammars);
    drop(set);
    Duration::ZERO
}

/// Names under which to look for the grammar of a block; nothing for text.
fn tokens(language: &str) -> Option<[String; 3]> {
    let lower = language.to_lowercase();
    let canonical = match lower.as_str() {
        "plain" | "plaintext" => "text",
        "jsonc" => "json",
        "sh" => "bash",
        "c++" => "cpp",
        "cs" => "csharp",
        "scss" => "css",
        "ex" => "elixir",
        "js" => "javascript",
        "kt" | "kts" | "ktm" => "kotlin",
        "makefile" => "make",
        "md" | "mdx" => "markdown",
        "markdown-inline" => "markdown_inline",
        "php3" | "php4" | "php5" | "phtml" => "php",
        "protobuf" => "proto",
        "py" | "pyi" => "python",
        "rb" => "ruby",
        "rs" => "rust",
        "ts" => "typescript",
        "yml" => "yaml",
        other => other,
    };
    let alias = match canonical {
        "text" => return None,
        "csharp" => "cs",
        "make" => "Makefile",
        "markdown_inline" => "md",
        "embedded_template" | "ejs" => "erb",
        other => other,
    };
    Some([language.to_owned(), canonical.to_owned(), alias.to_owned()])
}

/// Runs `text` through syntect and keeps the passages that have a name.
fn parse(
    syntaxes: &SyntaxSet,
    syntax: &SyntaxReference,
    text: &str,
) -> Vec<(Range<usize>, &'static str)> {
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut names = HashMap::<Scope, Option<&'static str>>::new();
    let mut highlights = Vec::new();
    let mut offset = 0;

    let mut push = |range: Range<usize>,
                    scopes: &ScopeStack,
                    highlights: &mut Vec<(Range<usize>, &'static str)>| {
        if range.is_empty() {
            return;
        }
        // The closest name wins: the quotes of a string take the colour of the
        // string, not that of the punctuation.
        let name = scopes
            .scopes
            .iter()
            .rev()
            .find_map(|scope| *names.entry(*scope).or_insert_with(|| semantic_name(*scope)));
        if let Some(name) = name {
            match highlights.last_mut() {
                Some((last, last_name)) if last.end == range.start && *last_name == name => {
                    last.end = range.end;
                }
                _ => highlights.push((range, name)),
            }
        }
    };

    for line in LinesWithEndings::from(text) {
        // A line that syntect does not understand keeps the earlier context:
        // the next one starts from there.
        if let Ok(operations) = parser.parse_line(line, syntaxes) {
            let mut cursor = 0;
            for (index, operation) in operations {
                push(offset + cursor..offset + index, &scopes, &mut highlights);
                let _ = scopes.apply(&operation);
                cursor = index;
            }
            push(
                offset + cursor..offset + line.len(),
                &scopes,
                &mut highlights,
            );
        }
        offset += line.len();
    }
    highlights
}

fn semantic_name(scope: Scope) -> Option<&'static str> {
    let scope = scope.build_string();
    let is = |prefix: &str| {
        scope == prefix
            || scope
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
    };

    let name = if is("punctuation.definition.string")
        || is("punctuation.definition.comment")
        || is("invalid")
        || is("meta")
        || is("source")
        || is("text")
    {
        // The delimiters follow what they delimit; the rest contains without a
        // colour of its own.
        return None;
    } else if is("comment.block.documentation") || is("comment.line.documentation") {
        "comment.doc"
    } else if is("comment") {
        "comment"
    } else if is("constant.character.escape") {
        "string.escape"
    } else if is("string.regexp") {
        "string.regex"
    } else if is("string") {
        "string"
    } else if is("constant.numeric") {
        "number"
    } else if is("constant.language.boolean") {
        "boolean"
    } else if is("constant") || is("support.constant") || is("entity.name.constant") {
        "constant"
    } else if is("keyword.operator") {
        "operator"
    } else if is("keyword.control.import") || is("meta.preprocessor") {
        "preproc"
    } else if is("keyword") || is("storage.modifier") {
        "keyword"
    } else if is("storage.type") {
        // `fn`, `class` and `let` declare, `int` and `bool` are types.
        if [
            "class",
            "enum",
            "function",
            "impl",
            "interface",
            "module",
            "namespace",
            "struct",
            "trait",
            "type",
            "let",
            "var",
            "const",
        ]
        .iter()
        .any(|word| scope.contains(word))
        {
            "keyword"
        } else {
            "type"
        }
    } else if is("entity.name.function")
        || is("support.function")
        || is("variable.function")
        || is("meta.function-call")
    {
        "function"
    } else if is("entity.name.type")
        || is("entity.name.class")
        || is("entity.name.struct")
        || is("entity.name.enum")
        || is("entity.name.trait")
        || is("entity.name.interface")
        || is("entity.other.inherited-class")
        || is("support.type")
        || is("support.class")
    {
        "type"
    } else if is("entity.name.tag") {
        "tag"
    } else if is("entity.other.attribute-name") {
        "attribute"
    } else if is("entity.name.label") {
        "label"
    } else if is("entity.name.section") || is("markup.heading") {
        "title"
    } else if is("variable.language") {
        "variable.special"
    } else if is("variable.other.member")
        || is("variable.other.property")
        || is("support.variable.property")
        || is("meta.mapping.key")
    {
        "property"
    } else if is("variable") {
        "variable"
    } else if is("markup.bold") {
        "emphasis.strong"
    } else if is("markup.italic") {
        "emphasis"
    } else if is("markup.underline.link") {
        "link_uri"
    } else if is("markup.raw") {
        "text.literal"
    } else if is("markup.list") {
        "punctuation.list_marker"
    } else if is("punctuation.section") || is("punctuation.definition.block") {
        "punctuation.bracket"
    } else if is("punctuation.separator") || is("punctuation.terminator") {
        "punctuation.delimiter"
    } else if is("punctuation") {
        "punctuation"
    } else {
        return None;
    };
    Some(name)
}

/// Colours of the whole block, without a hole between the passages.
fn styles(
    spans: &[(Range<usize>, &'static str)],
    length: usize,
    resolver: &dyn HighlightStyleResolver,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut runs = Vec::with_capacity(spans.len() * 2 + 1);
    let mut cursor = 0;
    for (span, name) in spans {
        if cursor < span.start {
            runs.push((cursor..span.start, HighlightStyle::default()));
        }
        runs.push((span.clone(), resolver.style(name).unwrap_or_default()));
        cursor = span.end;
    }
    if cursor < length {
        runs.push((cursor..length, HighlightStyle::default()));
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(language: &'static str, code: &'static str) -> Vec<(&'static str, &'static str)> {
        spans(&language.into(), &code.into())
            .iter()
            .map(|(range, name)| (&code[range.clone()], *name))
            .collect()
    }

    /// A single test: the state is common to the whole program.
    #[test]
    fn colors_survive_the_release_of_the_grammars() {
        let code = "fn main() {\n    println!(\"Bienvenue\"); // salut\n}\n";
        let before = named("rust", code);
        for expected in [
            ("fn", "keyword"),
            ("main", "function"),
            ("\"Bienvenue\"", "string"),
            ("// salut\n", "comment"),
        ] {
            assert!(
                before.contains(&expected),
                "{expected:?} absent de {before:?}"
            );
        }
        let left = release(Instant::now());
        assert!(
            !left.is_zero() && left <= IDLE,
            "utilisées à l'instant : gardées"
        );
        assert!(grammars().set.is_some());
        assert!(release(Instant::now() + IDLE).is_zero());
        assert!(grammars().set.is_none());

        // Known block: same colours, without loading the grammars again.
        assert_eq!(named("rust", code), before);
        assert!(grammars().set.is_none());
        // Plain text does not load them again either.
        assert!(named("text", "bonjour").is_empty());
        assert!(grammars().set.is_none());

        // New block: they come back by themselves.
        assert!(named("py", "def f(): return 1").contains(&("1", "number")));
        assert!(named("yml", "a: true").contains(&("true", "boolean")));
        assert!(named("langue-inconnue", "x = 1").is_empty());
        assert!(grammars().set.is_some());

        for i in 0..KEPT_BLOCKS + 5 {
            spans(&"text-inconnu".into(), &format!("bloc {i}").into());
        }
        assert_eq!(grammars().known.len(), KEPT_BLOCKS);
        assert!(release(Instant::now() + IDLE).is_zero());
    }

    #[test]
    fn styles_cover_the_whole_block_in_order() {
        struct Plain;
        impl HighlightStyleResolver for Plain {
            fn style(&self, _: &str) -> Option<HighlightStyle> {
                None
            }
        }
        let ranges: Vec<_> = styles(&[(2..4, "keyword"), (4..8, "string")], 10, &Plain)
            .into_iter()
            .map(|(range, _)| range)
            .collect();
        assert_eq!(ranges, [0..2, 2..4, 4..8, 8..10]);
    }
}
