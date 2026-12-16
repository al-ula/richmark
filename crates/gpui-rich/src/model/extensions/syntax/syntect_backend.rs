//! Syntax highlighting powered by `syntect` and `two-face`'s extended syntax collection.
//!
//! Maps TextMate scopes onto semantic highlight names (`"keyword"`, `"string"`, `"comment"`, etc.)
//! so colors follow the active [`super::SyntaxPalette`] or host application theme.

use super::{SyntaxHighlightBackend, SyntaxHighlightSpan, SyntaxLanguageInfo};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::OnceLock;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
static SUPPORTED_LANGUAGES: OnceLock<Vec<SyntaxLanguageInfo>> = OnceLock::new();

fn syntax_set() -> &'static SyntaxSet {
    SYNTAXES.get_or_init(two_face::syntax::extra_newlines)
}

/// Pure-Rust [`SyntaxHighlightBackend`] backed by `syntect` and `two-face`'s syntax definitions.
#[derive(Clone, Copy, Debug, Default)]
pub struct SyntectBackend;

impl SyntectBackend {
    /// Creates a [`SyntectBackend`] sharing the lazily initialized global syntax set.
    pub const fn new() -> Self {
        Self
    }

    /// Returns `true` when `language` resolves to a non-plain-text syntax definition.
    pub fn supports_language(&self, language: &str) -> bool {
        find_syntax(language).is_some()
    }
}

impl SyntaxHighlightBackend for SyntectBackend {
    fn is_warm(&self) -> bool {
        SYNTAXES.get().is_some()
    }

    fn warm_up(&self) {
        let _syntaxes = syntax_set();
    }

    fn supported_languages(&self) -> Vec<SyntaxLanguageInfo> {
        SUPPORTED_LANGUAGES
            .get_or_init(build_supported_languages)
            .clone()
    }

    fn highlight(&self, language: &str, code: &str) -> Vec<SyntaxHighlightSpan> {
        let Some(syntax) = find_syntax(language) else {
            return Vec::new();
        };
        parse(syntax, code)
    }
}

fn normalize_language_name(name: &str) -> String {
    let lowered = name.to_ascii_lowercase();
    match lowered.as_str() {
        "plain" | "plaintext" => "text".to_owned(),
        "jsonc" => "json".to_owned(),
        "sh" => "bash".to_owned(),
        "c++" => "cpp".to_owned(),
        "cs" => "csharp".to_owned(),
        "scss" => "css".to_owned(),
        "ex" => "elixir".to_owned(),
        "js" => "javascript".to_owned(),
        "kt" | "kts" | "ktm" => "kotlin".to_owned(),
        "makefile" => "make".to_owned(),
        "md" | "mdx" => "markdown".to_owned(),
        "markdown-inline" => "markdown_inline".to_owned(),
        "php3" | "php4" | "php5" | "phtml" => "php".to_owned(),
        "protobuf" => "proto".to_owned(),
        "py" | "pyi" => "python".to_owned(),
        "rb" => "ruby".to_owned(),
        "rs" => "rust".to_owned(),
        "ts" => "typescript".to_owned(),
        "yml" => "yaml".to_owned(),
        _ => lowered,
    }
}

fn build_supported_languages() -> Vec<SyntaxLanguageInfo> {
    let syntaxes = syntax_set();
    let mut seen_ids = HashSet::new();
    let mut languages = Vec::new();
    for syntax in syntaxes.syntaxes() {
        if syntax.hidden || syntax.name == "Plain Text" {
            continue;
        }
        let raw_id = syntax
            .file_extensions
            .first()
            .map(String::as_str)
            .unwrap_or(syntax.name.as_str());
        let id = normalize_language_name(raw_id);
        if id.is_empty() || id == "text" || !seen_ids.insert(id.clone()) {
            continue;
        }
        let mut aliases = Vec::new();
        for extension in &syntax.file_extensions {
            let lowered = extension.to_ascii_lowercase();
            if lowered != id && !aliases.contains(&lowered) {
                aliases.push(lowered);
            }
        }
        let lowered_name = syntax.name.to_ascii_lowercase();
        if lowered_name != id && !aliases.contains(&lowered_name) {
            aliases.push(lowered_name);
        }
        languages.push(SyntaxLanguageInfo {
            id,
            name: syntax.name.clone(),
            aliases,
        });
    }
    languages.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
    });
    languages
}

fn find_syntax(language: &str) -> Option<&'static SyntaxReference> {
    let trimmed = language.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Fenced code block info strings may carry comma- or space-separated attributes
    // (for example `rust,no_run` or `ts title="demo.ts"`).
    let primary = trimmed
        .split(|character: char| character.is_whitespace() || character == ',')
        .next()
        .unwrap_or(trimmed);
    let syntaxes = syntax_set();
    let canonical = normalize_language_name(primary);
    let alias = match canonical.as_str() {
        "text" => return None,
        "csharp" => "cs",
        "make" => "Makefile",
        "markdown_inline" => "md",
        "embedded_template" | "ejs" => "erb",
        other => other,
    };
    [primary, canonical.as_str(), alias]
        .into_iter()
        .find_map(|token| syntaxes.find_syntax_by_token(token))
        .filter(|syntax| syntax.name != "Plain Text")
}

fn cached_semantic_name(scope: Scope) -> Option<&'static str> {
    use std::sync::RwLock;

    static SCOPE_NAMES: OnceLock<RwLock<HashMap<Scope, Option<&'static str>>>> = OnceLock::new();
    let cache = SCOPE_NAMES.get_or_init(|| RwLock::new(HashMap::new()));
    if let Ok(guard) = cache.read()
        && let Some(&name) = guard.get(&scope)
    {
        return name;
    }
    let resolved = semantic_name(scope);
    if let Ok(mut guard) = cache.write() {
        guard.insert(scope, resolved);
    }
    resolved
}

fn parse(syntax: &SyntaxReference, text: &str) -> Vec<SyntaxHighlightSpan> {
    let syntaxes = syntax_set();
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut names = HashMap::<Scope, Option<&'static str>>::new();
    let mut highlights = Vec::<SyntaxHighlightSpan>::new();
    let mut offset = 0;

    let mut push =
        |range: Range<usize>, scopes: &ScopeStack, highlights: &mut Vec<SyntaxHighlightSpan>| {
            if range.is_empty() {
                return;
            }
            // Innermost semantic scope wins so string/comment delimiters inherit their container.
            let name = scopes.scopes.iter().rev().find_map(|scope| {
                *names
                    .entry(*scope)
                    .or_insert_with(|| cached_semantic_name(*scope))
            });
            if let Some(name) = name {
                match highlights.last_mut() {
                    Some(last) if last.range.end == range.start && last.name == name => {
                        last.range.end = range.end;
                    }
                    _ => highlights.push(SyntaxHighlightSpan::new(range, name)),
                }
            }
        };

    for line in LinesWithEndings::from(text) {
        if let Ok(operations) = parser.parse_line(line, syntaxes) {
            let mut cursor = 0;
            for (index, operation) in operations {
                push(offset + cursor..offset + index, &scopes, &mut highlights);
                // Ignore unbalanced pop operations from imperfect TextMate grammars so the
                // remainder of the line still highlights cleanly.
                if let Err(_error) = scopes.apply(&operation) {}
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_code_fence_languages_resolve() {
        let backend = SyntectBackend::new();
        for language in [
            "rust",
            "rs",
            "rust,no_run",
            "toml",
            "typescript",
            "ts",
            "tsx",
            "javascript",
            "js",
            "python",
            "py",
            "bash",
            "sh",
            "yaml",
            "yml",
            "json",
            "jsonc",
            "markdown",
            "md",
            "go",
            "c",
            "cpp",
            "csharp",
            "java",
            "kotlin",
            "swift",
            "ruby",
            "html",
            "css",
            "sql",
            "diff",
            "make",
            "dockerfile",
            "zig",
            "lua",
            "php",
        ] {
            assert!(
                backend.supports_language(language),
                "expected syntax for `{language}`"
            );
        }
        assert!(!backend.supports_language("text"));
        assert!(!backend.supports_language("plaintext"));
        assert!(!backend.supports_language("no-such-language"));
    }

    #[test]
    fn syntect_emits_ordered_semantic_spans() {
        let backend = SyntectBackend::new();
        let code = "fn main() {\n    let answer = 42; // hello\n    let msg = \"ok\";\n}\n";
        let spans = backend.highlight("rust", code);

        let mut prev_end = 0;
        for span in &spans {
            assert!(span.range.start >= prev_end);
            assert!(span.range.start < span.range.end);
            assert!(code.is_char_boundary(span.range.start));
            assert!(code.is_char_boundary(span.range.end));
            prev_end = span.range.end;
        }

        let pairs: Vec<_> = spans
            .iter()
            .map(|span| (span.name, &code[span.range.clone()]))
            .collect();
        assert!(pairs.contains(&("keyword", "fn")), "{pairs:?}");
        assert!(pairs.contains(&("function", "main")), "{pairs:?}");
        assert!(pairs.contains(&("number", "42")), "{pairs:?}");
        assert!(pairs.contains(&("string", "\"ok\"")), "{pairs:?}");
        assert!(
            pairs
                .iter()
                .any(|(name, text)| *name == "comment" && text.contains("hello")),
            "{pairs:?}"
        );
    }
}
