//! Couleurs des blocs de code.
//!
//! Analyse reprise de `gpui-component` 0.12 (`highlighter/syntect_backend.rs`,
//! Apache-2.0) : mêmes grammaires (celles de bat), mêmes noms, mêmes couleurs.
//! La bibliothèque garde ses grammaires et leurs expressions régulières
//! compilées jusqu'à la fermeture, soit une quinzaine de Mo dès le premier bloc
//! de code affiché. Ici elles sont rendues après un moment sans nouveau bloc ;
//! les blocs déjà vus gardent leurs couleurs, qui tiennent en quelques octets.

use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use gpui::{App, HighlightStyle, SharedString};
use gpui_base::{TextViewDefaults, input::HighlightStyleResolver};
use gpui_component::highlighter::HighlightTheme;
use syntect::{
    parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};

/// Passages nommés d'un bloc, dans l'ordre et sans chevauchement.
type Spans = Arc<[(Range<usize>, &'static str)]>;

/// Sans nouveau bloc pendant ce temps, les grammaires quittent la mémoire. Les
/// relire prend une centaine de millisecondes : assez long pour ne pas le
/// refaire au fil d'une conversation où l'on échange du code.
const IDLE: Duration = Duration::from_secs(300);
/// Blocs dont les couleurs restent prêtes, les plus anciens partent d'abord.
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
    GRAMMARS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Branche ces couleurs sur tous les textes riches. À rappeler après chaque
/// `Theme::sync_base`, qui réinstalle les réglages de la bibliothèque.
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

/// Rend les grammaires une fois le calme revenu, puis s'arrête.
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

/// Temps qu'il reste à attendre avant de les rendre ; zéro quand c'est fait.
fn release(now: Instant) -> Duration {
    let mut grammars = grammars();
    if let Some((_, used)) = &grammars.set {
        let left = IDLE.saturating_sub(now.saturating_duration_since(*used));
        if !left.is_zero() {
            return left;
        }
    }
    let set = grammars.set.take();
    // La libération se fait hors du verrou : l'affichage peut l'attendre.
    drop(grammars);
    drop(set);
    Duration::ZERO
}

/// Noms sous lesquels chercher la grammaire d'un bloc ; rien pour du texte.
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

/// Passe `text` dans syntect et garde les passages qui portent un nom.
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
        // Le nom le plus proche l'emporte : les guillemets d'une chaîne
        // prennent la couleur de la chaîne, pas celle de la ponctuation.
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
        // Une ligne que syntect ne comprend pas garde le contexte d'avant : la
        // suivante repart de là.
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
        // Les délimiteurs suivent ce qu'ils délimitent ; le reste contient
        // sans couleur propre.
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
        // `fn`, `class` et `let` déclarent, `int` et `bool` sont des types.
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

/// Couleurs du bloc entier, sans trou entre les passages.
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

    /// Un seul test : l'état est commun à tout le programme.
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

        // Bloc connu : mêmes couleurs, sans recharger les grammaires.
        assert_eq!(named("rust", code), before);
        assert!(grammars().set.is_none());
        // Du texte simple ne les recharge pas non plus.
        assert!(named("text", "bonjour").is_empty());
        assert!(grammars().set.is_none());

        // Nouveau bloc : elles reviennent d'elles-mêmes.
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
