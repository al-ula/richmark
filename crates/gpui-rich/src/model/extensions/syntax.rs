//! Pure-Rust code block syntax highlighting contracts, semantic color palette, and optional
//! `syntect` backend.

#[cfg(feature = "syntect")]
mod syntect_backend;
#[cfg(feature = "syntect")]
#[cfg_attr(docsrs, doc(cfg(feature = "syntect")))]
pub use syntect_backend::SyntectBackend;

use crate::model::block::BlockId;
use crate::model::decoration::{
    BlockByteRange, DecorationContext, DecorationProvider, DecorationWriter, InlineDecorationStyle,
};
use crate::model::query::ExtensionQuery;
use crate::model::source::SourceBuffer;
use crate::model::style::RgbaColor;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// Default decoration priority used for syntax highlighting foreground overrides.
///
/// Kept below `0` so higher-priority ephemeral decorations (for example diagnostics or active
/// annotations using default priority `0`) take precedence over syntax colors.
pub const SYNTAX_DECORATION_PRIORITY: i32 = -10;

const DEFAULT_CACHE_CAPACITY: usize = 256;

/// A single non-overlapping UTF-8 byte range tagged with a semantic highlight name
/// (such as `"keyword"`, `"string"`, `"comment"`, `"function"`, or `"type"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxHighlightSpan {
    /// Half-open UTF-8 byte range within the code block's text.
    pub range: Range<usize>,
    /// Semantic highlight name resolved against a [`SyntaxPalette`].
    pub name: &'static str,
}

impl SyntaxHighlightSpan {
    /// Creates a syntax highlight span for `range` with semantic highlight `name`.
    pub const fn new(range: Range<usize>, name: &'static str) -> Self {
        Self { range, name }
    }
}

/// Metadata describing one language supported by a [`SyntaxHighlightBackend`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxLanguageInfo {
    /// Canonical lowercase identifier stored in a code block (for example `"rust"`).
    pub id: String,
    /// Human-readable display label (for example `"Rust"`).
    pub name: String,
    /// Optional lowercase aliases or file extensions for search matching.
    pub aliases: Vec<String>,
}

/// Pluggable pure-Rust backend that tokenizes code blocks into semantic highlight spans.
pub trait SyntaxHighlightBackend: Send + Sync {
    /// Returns `true` when syntax definitions are already initialized and ready for use.
    fn is_warm(&self) -> bool {
        true
    }

    /// Optional hook to pre-initialize syntax definitions off the UI thread.
    fn warm_up(&self) {}

    /// Optional catalog of languages supported by this backend.
    fn supported_languages(&self) -> Vec<SyntaxLanguageInfo> {
        Vec::new()
    }

    /// Highlights `code` using the grammar matching `language` and returns ordered,
    /// non-overlapping [`SyntaxHighlightSpan`]s.
    ///
    /// Returns an empty vector when `language` is unknown or represents plain text.
    fn highlight(&self, language: &str, code: &str) -> Vec<SyntaxHighlightSpan>;
}

/// Current background activity status of an installed syntax highlighting extension.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyntaxHighlightStatus {
    /// `true` while syntax definitions are being initialized in the background.
    pub warming_up: bool,
    /// Number of code blocks currently being highlighted in the background.
    pub pending_blocks: usize,
    /// `true` while a revealed source buffer highlight pass is running in the background.
    pub pending_source: bool,
    /// Deduplicated, sorted language identifiers currently being highlighted in the background.
    pub pending_languages: Vec<String>,
}

impl SyntaxHighlightStatus {
    /// Returns `true` when any background syntax warm-up or highlight task is active.
    pub fn is_busy(&self) -> bool {
        self.warming_up || self.pending_blocks > 0 || self.pending_source
    }
}

/// Typed [`ExtensionQuery`] returning the active [`SyntaxHighlightStatus`] for a view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyntaxHighlightStatusQuery;

impl ExtensionQuery for SyntaxHighlightStatusQuery {
    const ID: &'static str = "gpui_rich.syntax.status";
    type Output = SyntaxHighlightStatus;
}

/// Typed [`ExtensionQuery`] returning languages supported by the active syntax backend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SupportedSyntaxLanguagesQuery;

impl ExtensionQuery for SupportedSyntaxLanguagesQuery {
    const ID: &'static str = "gpui_rich.syntax.supported_languages";
    type Output = Vec<SyntaxLanguageInfo>;
}

/// Semantic syntax highlighting color palette mapped by highlight name.
///
/// Uses the same semantic highlight names as `gpui-kit` (`"keyword"`, `"string"`, `"comment"`,
/// `"comment.doc"`, `"function"`, `"type"`, `"number"`, etc.) with dot-prefix fallback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SyntaxPalette {
    pub attribute: Option<RgbaColor>,
    pub boolean: Option<RgbaColor>,
    pub comment: Option<RgbaColor>,
    pub comment_doc: Option<RgbaColor>,
    pub constant: Option<RgbaColor>,
    pub constructor: Option<RgbaColor>,
    pub embedded: Option<RgbaColor>,
    pub emphasis: Option<RgbaColor>,
    pub emphasis_strong: Option<RgbaColor>,
    pub enum_: Option<RgbaColor>,
    pub function: Option<RgbaColor>,
    pub hint: Option<RgbaColor>,
    pub keyword: Option<RgbaColor>,
    pub label: Option<RgbaColor>,
    pub link_text: Option<RgbaColor>,
    pub link_uri: Option<RgbaColor>,
    pub number: Option<RgbaColor>,
    pub operator: Option<RgbaColor>,
    pub predictive: Option<RgbaColor>,
    pub preproc: Option<RgbaColor>,
    pub primary: Option<RgbaColor>,
    pub property: Option<RgbaColor>,
    pub punctuation: Option<RgbaColor>,
    pub punctuation_bracket: Option<RgbaColor>,
    pub punctuation_delimiter: Option<RgbaColor>,
    pub punctuation_list_marker: Option<RgbaColor>,
    pub punctuation_special: Option<RgbaColor>,
    pub string: Option<RgbaColor>,
    pub string_escape: Option<RgbaColor>,
    pub string_regex: Option<RgbaColor>,
    pub string_special: Option<RgbaColor>,
    pub string_special_symbol: Option<RgbaColor>,
    pub tag: Option<RgbaColor>,
    pub tag_doctype: Option<RgbaColor>,
    pub text_code_span: Option<RgbaColor>,
    pub text_literal: Option<RgbaColor>,
    pub title: Option<RgbaColor>,
    pub type_: Option<RgbaColor>,
    pub variable: Option<RgbaColor>,
    pub variable_special: Option<RgbaColor>,
    pub variant: Option<RgbaColor>,
}

impl SyntaxPalette {
    /// Default light-mode semantic syntax palette.
    pub const fn light() -> Self {
        Self {
            attribute: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            boolean: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            comment: Some(RgbaColor::rgb(0x6e, 0x77, 0x81)),
            comment_doc: Some(RgbaColor::rgb(0x57, 0x60, 0x6a)),
            constant: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            constructor: Some(RgbaColor::rgb(0x95, 0x38, 0x00)),
            embedded: None,
            emphasis: Some(RgbaColor::rgb(0x24, 0x29, 0x2f)),
            emphasis_strong: Some(RgbaColor::rgb(0x24, 0x29, 0x2f)),
            enum_: Some(RgbaColor::rgb(0x95, 0x38, 0x00)),
            function: Some(RgbaColor::rgb(0x82, 0x50, 0xdf)),
            hint: Some(RgbaColor::rgb(0x6e, 0x77, 0x81)),
            keyword: Some(RgbaColor::rgb(0xcf, 0x22, 0x2e)),
            label: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            link_text: Some(RgbaColor::rgb(0x09, 0x69, 0xda)),
            link_uri: Some(RgbaColor::rgb(0x0a, 0x30, 0x69)),
            number: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            operator: Some(RgbaColor::rgb(0xcf, 0x22, 0x2e)),
            predictive: Some(RgbaColor::rgb(0x6e, 0x77, 0x81)),
            preproc: Some(RgbaColor::rgb(0xcf, 0x22, 0x2e)),
            primary: Some(RgbaColor::rgb(0x24, 0x29, 0x2f)),
            property: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            punctuation: Some(RgbaColor::rgb(0x57, 0x60, 0x6a)),
            punctuation_bracket: Some(RgbaColor::rgb(0x57, 0x60, 0x6a)),
            punctuation_delimiter: Some(RgbaColor::rgb(0x57, 0x60, 0x6a)),
            punctuation_list_marker: Some(RgbaColor::rgb(0x95, 0x38, 0x00)),
            punctuation_special: Some(RgbaColor::rgb(0xcf, 0x22, 0x2e)),
            string: Some(RgbaColor::rgb(0x0a, 0x30, 0x69)),
            string_escape: Some(RgbaColor::rgb(0x11, 0x63, 0x29)),
            string_regex: Some(RgbaColor::rgb(0x11, 0x63, 0x29)),
            string_special: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            string_special_symbol: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            tag: Some(RgbaColor::rgb(0x11, 0x63, 0x29)),
            tag_doctype: Some(RgbaColor::rgb(0x6e, 0x77, 0x81)),
            text_code_span: Some(RgbaColor::rgb(0x0a, 0x30, 0x69)),
            text_literal: Some(RgbaColor::rgb(0x0a, 0x30, 0x69)),
            title: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            type_: Some(RgbaColor::rgb(0x95, 0x38, 0x00)),
            variable: Some(RgbaColor::rgb(0x24, 0x29, 0x2f)),
            variable_special: Some(RgbaColor::rgb(0x05, 0x50, 0xae)),
            variant: Some(RgbaColor::rgb(0x95, 0x38, 0x00)),
        }
    }

    /// Default dark-mode semantic syntax palette.
    pub const fn dark() -> Self {
        Self {
            attribute: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            boolean: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            comment: Some(RgbaColor::rgb(0x8b, 0x94, 0x9e)),
            comment_doc: Some(RgbaColor::rgb(0x9e, 0xa7, 0xb3)),
            constant: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            constructor: Some(RgbaColor::rgb(0xff, 0xa6, 0x57)),
            embedded: None,
            emphasis: Some(RgbaColor::rgb(0xe6, 0xed, 0xf3)),
            emphasis_strong: Some(RgbaColor::rgb(0xe6, 0xed, 0xf3)),
            enum_: Some(RgbaColor::rgb(0xff, 0xa6, 0x57)),
            function: Some(RgbaColor::rgb(0xd2, 0xa8, 0xff)),
            hint: Some(RgbaColor::rgb(0x8b, 0x94, 0x9e)),
            keyword: Some(RgbaColor::rgb(0xff, 0x7b, 0x72)),
            label: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            link_text: Some(RgbaColor::rgb(0x58, 0xa6, 0xff)),
            link_uri: Some(RgbaColor::rgb(0xa5, 0xd6, 0xff)),
            number: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            operator: Some(RgbaColor::rgb(0xff, 0x7b, 0x72)),
            predictive: Some(RgbaColor::rgb(0x8b, 0x94, 0x9e)),
            preproc: Some(RgbaColor::rgb(0xff, 0x7b, 0x72)),
            primary: Some(RgbaColor::rgb(0xe6, 0xed, 0xf3)),
            property: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            punctuation: Some(RgbaColor::rgb(0xb1, 0xba, 0xc4)),
            punctuation_bracket: Some(RgbaColor::rgb(0xb1, 0xba, 0xc4)),
            punctuation_delimiter: Some(RgbaColor::rgb(0xb1, 0xba, 0xc4)),
            punctuation_list_marker: Some(RgbaColor::rgb(0xff, 0xa6, 0x57)),
            punctuation_special: Some(RgbaColor::rgb(0xff, 0x7b, 0x72)),
            string: Some(RgbaColor::rgb(0xa5, 0xd6, 0xff)),
            string_escape: Some(RgbaColor::rgb(0x7e, 0xe7, 0x87)),
            string_regex: Some(RgbaColor::rgb(0x7e, 0xe7, 0x87)),
            string_special: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            string_special_symbol: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            tag: Some(RgbaColor::rgb(0x7e, 0xe7, 0x87)),
            tag_doctype: Some(RgbaColor::rgb(0x8b, 0x94, 0x9e)),
            text_code_span: Some(RgbaColor::rgb(0xa5, 0xd6, 0xff)),
            text_literal: Some(RgbaColor::rgb(0xa5, 0xd6, 0xff)),
            title: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            type_: Some(RgbaColor::rgb(0xff, 0xa6, 0x57)),
            variable: Some(RgbaColor::rgb(0xe6, 0xed, 0xf3)),
            variable_special: Some(RgbaColor::rgb(0x79, 0xc0, 0xff)),
            variant: Some(RgbaColor::rgb(0xff, 0xa6, 0x57)),
        }
    }

    /// Resolves the foreground color for a semantic highlight `name`, falling back to its
    /// dot-separated prefix when a more specific token is unset.
    pub fn color(&self, name: &str) -> Option<RgbaColor> {
        if name.is_empty() {
            return None;
        }
        let exact = match name {
            "attribute" => self.attribute,
            "boolean" => self.boolean,
            "comment" => self.comment,
            "comment.doc" => self.comment_doc,
            "constant" => self.constant,
            "constructor" => self.constructor,
            "embedded" => self.embedded,
            "emphasis" => self.emphasis,
            "emphasis.strong" => self.emphasis_strong,
            "enum" => self.enum_,
            "function" => self.function,
            "hint" => self.hint,
            "keyword" => self.keyword,
            "label" => self.label,
            "link_text" => self.link_text,
            "link_uri" => self.link_uri,
            "number" => self.number,
            "operator" => self.operator,
            "predictive" => self.predictive,
            "preproc" => self.preproc,
            "primary" => self.primary,
            "property" => self.property,
            "punctuation" => self.punctuation,
            "punctuation.bracket" => self.punctuation_bracket,
            "punctuation.delimiter" => self.punctuation_delimiter,
            "punctuation.list_marker" => self.punctuation_list_marker,
            "punctuation.special" => self.punctuation_special,
            "string" => self.string,
            "string.escape" => self.string_escape,
            "string.regex" => self.string_regex,
            "string.special" => self.string_special,
            "string.special.symbol" => self.string_special_symbol,
            "tag" => self.tag,
            "tag.doctype" => self.tag_doctype,
            "text.code.span" => self.text_code_span,
            "text.literal" => self.text_literal,
            "title" => self.title,
            "type" => self.type_,
            "variable" => self.variable,
            "variable.special" => self.variable_special,
            "variant" => self.variant,
            _ => None,
        };
        if exact.is_some() {
            exact
        } else if let Some((prefix, _)) = name.rsplit_once('.') {
            self.color(prefix)
        } else {
            None
        }
    }
}

struct CachedBlockHighlights {
    version: u64,
    language: String,
    text_len: usize,
    spans: Vec<SyntaxHighlightSpan>,
}

/// Version-keyed cache of parsed [`SyntaxHighlightSpan`]s per code block.
pub struct SyntaxHighlightCache {
    entries: HashMap<BlockId, CachedBlockHighlights>,
    capacity: usize,
}

impl Default for SyntaxHighlightCache {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_CAPACITY)
    }
}

impl SyntaxHighlightCache {
    /// Creates a cache storing parsed spans for up to `capacity` code blocks.
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            capacity: capacity.max(1),
        }
    }

    /// Clears all cached highlight spans.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns cached spans when `(block_id, version, language, text_len)` matches an existing
    /// cache entry without running the backend.
    pub fn get_cached(
        &self,
        block_id: BlockId,
        version: u64,
        language: &str,
        text_len: usize,
    ) -> Option<&[SyntaxHighlightSpan]> {
        let entry = self.entries.get(&block_id)?;
        if entry.version == version && entry.text_len == text_len && entry.language == language {
            Some(entry.spans.as_slice())
        } else {
            None
        }
    }

    /// Stores computed highlight spans for `(block_id, version, language, text_len)`.
    pub fn insert(
        &mut self,
        block_id: BlockId,
        version: u64,
        language: String,
        text_len: usize,
        spans: Vec<SyntaxHighlightSpan>,
    ) {
        if self.entries.len() >= self.capacity && !self.entries.contains_key(&block_id) {
            self.entries.clear();
        }
        self.entries.insert(
            block_id,
            CachedBlockHighlights {
                version,
                language,
                text_len,
                spans,
            },
        );
    }

    /// Returns cached spans for `(block_id, version, language, text)` or computes and caches them
    /// using `backend`.
    pub fn get_or_highlight(
        &mut self,
        block_id: BlockId,
        version: u64,
        language: &str,
        text: &str,
        backend: &dyn SyntaxHighlightBackend,
    ) -> &[SyntaxHighlightSpan] {
        if self
            .get_cached(block_id, version, language, text.len())
            .is_none()
        {
            let spans = backend.highlight(language, text);
            self.insert(block_id, version, language.to_owned(), text.len(), spans);
        }
        self.entries
            .get(&block_id)
            .map_or(&[], |entry| entry.spans.as_slice())
    }
}

/// Emits precomputed [`SyntaxHighlightSpan`]s into `writer` using `palette`.
pub fn emit_syntax_spans(
    spans: &[SyntaxHighlightSpan],
    palette: &SyntaxPalette,
    writer: &mut DecorationWriter<'_>,
) {
    for span in spans {
        let Some(color) = palette.color(span.name) else {
            continue;
        };
        if let Err(error) = writer.push_inline(
            BlockByteRange::from_usize_range(span.range.clone()),
            InlineDecorationStyle::new()
                .with_foreground(color)
                .with_priority(SYNTAX_DECORATION_PRIORITY),
        ) {
            eprintln!("gpui-rich: syntax highlight decoration rejected: {error}");
        }
    }
}

/// Emits syntax highlight decorations for `context.block` using `backend`, `cache`, and `palette`.
pub fn emit_code_block_syntax_decorations(
    context: &DecorationContext<'_>,
    backend: &dyn SyntaxHighlightBackend,
    cache: &mut SyntaxHighlightCache,
    palette: &SyntaxPalette,
    writer: &mut DecorationWriter<'_>,
) {
    let Some(code) = context.block.kind().code_block_data() else {
        return;
    };
    let Some(language) = code.language.as_deref() else {
        return;
    };
    let language = language.trim();
    if language.is_empty() {
        return;
    }
    let Some(content) = context.block.kind().inline_content() else {
        return;
    };
    let text = content.text.as_str();
    if text.is_empty() {
        return;
    }

    let spans = cache.get_or_highlight(
        context.block.id,
        context.block.version,
        language,
        text,
        backend,
    );
    emit_syntax_spans(spans, palette, writer);
}

/// Revision-keyed cache of whole-buffer [`SyntaxHighlightSpan`]s for revealed source mode.
#[derive(Default)]
pub struct SourceSyntaxCache {
    revision: u64,
    text_len: usize,
    language: String,
    spans: Vec<SyntaxHighlightSpan>,
    populated: bool,
}

impl SourceSyntaxCache {
    /// Creates an empty [`SourceSyntaxCache`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns cached whole-buffer spans when `(revision, language, text_len)` matches.
    pub fn get_cached(
        &self,
        revision: u64,
        language: &str,
        text_len: usize,
    ) -> Option<&[SyntaxHighlightSpan]> {
        if self.populated
            && self.revision == revision
            && self.text_len == text_len
            && self.language == language
        {
            Some(self.spans.as_slice())
        } else {
            None
        }
    }

    /// Stores whole-buffer spans for `(revision, language, text_len)`.
    pub fn insert(
        &mut self,
        revision: u64,
        language: String,
        text_len: usize,
        spans: Vec<SyntaxHighlightSpan>,
    ) {
        self.spans = spans;
        self.revision = revision;
        self.text_len = text_len;
        self.language = language;
        self.populated = true;
    }

    /// Returns cached whole-buffer spans for `(revision, language, text)` or recomputes them.
    pub fn get_or_highlight(
        &mut self,
        revision: u64,
        language: &str,
        text: &str,
        backend: &dyn SyntaxHighlightBackend,
    ) -> &[SyntaxHighlightSpan] {
        if self.get_cached(revision, language, text.len()).is_none() {
            let spans = backend.highlight(language, text);
            self.insert(revision, language.to_owned(), text.len(), spans);
        }
        &self.spans
    }

    /// Emits precomputed whole-buffer `spans` sliced to `line_byte_range` into `writer`.
    pub fn emit_spans_for_line(
        spans: &[SyntaxHighlightSpan],
        line_byte_range: Range<usize>,
        palette: &SyntaxPalette,
        writer: &mut DecorationWriter<'_>,
    ) {
        if line_byte_range.is_empty() {
            return;
        }
        let first = spans.partition_point(|span| span.range.end <= line_byte_range.start);
        for span in &spans[first..] {
            if span.range.start >= line_byte_range.end {
                break;
            }
            let start = span.range.start.max(line_byte_range.start) - line_byte_range.start;
            let end = span.range.end.min(line_byte_range.end) - line_byte_range.start;
            if start >= end {
                continue;
            }
            let Some(color) = palette.color(span.name) else {
                continue;
            };
            if let Err(error) = writer.push_inline(
                BlockByteRange::from_usize_range(start..end),
                InlineDecorationStyle::new()
                    .with_foreground(color)
                    .with_priority(SYNTAX_DECORATION_PRIORITY),
            ) {
                eprintln!("gpui-rich: source syntax decoration rejected: {error}");
            }
        }
    }

    /// Emits syntax highlight decorations for one revealed source line (`line_byte_range`) using a
    /// cached whole-buffer highlight pass.
    pub fn emit_line_decorations(
        &mut self,
        buffer: &SourceBuffer,
        language: &str,
        line_byte_range: Range<usize>,
        backend: &dyn SyntaxHighlightBackend,
        palette: &SyntaxPalette,
        writer: &mut DecorationWriter<'_>,
    ) {
        if line_byte_range.is_empty() || language.trim().is_empty() {
            return;
        }
        let spans = self.get_or_highlight(buffer.revision(), language, buffer.text(), backend);
        Self::emit_spans_for_line(spans, line_byte_range, palette, writer);
    }
}

/// Pure-Rust [`DecorationProvider`] applying a [`SyntaxHighlightBackend`] and fixed
/// [`SyntaxPalette`] to visible code blocks.
pub struct SyntaxDecorationProvider {
    backend: Arc<dyn SyntaxHighlightBackend>,
    palette: SyntaxPalette,
    cache: RefCell<SyntaxHighlightCache>,
}

impl SyntaxDecorationProvider {
    /// Creates a provider backed by `backend` and `palette`.
    pub fn new(backend: Arc<dyn SyntaxHighlightBackend>, palette: SyntaxPalette) -> Self {
        Self {
            backend,
            palette,
            cache: RefCell::new(SyntaxHighlightCache::default()),
        }
    }

    /// Creates a provider using the built-in [`SyntectBackend`] and `palette`.
    #[cfg(feature = "syntect")]
    #[cfg_attr(docsrs, doc(cfg(feature = "syntect")))]
    pub fn syntect(palette: SyntaxPalette) -> Self {
        Self::new(Arc::new(SyntectBackend::new()), palette)
    }
}

impl DecorationProvider for SyntaxDecorationProvider {
    fn collect_decorations(
        &self,
        context: &DecorationContext<'_>,
        writer: &mut DecorationWriter<'_>,
    ) {
        let mut cache = self.cache.borrow_mut();
        emit_code_block_syntax_decorations(
            context,
            self.backend.as_ref(),
            &mut cache,
            &self.palette,
            writer,
        );
    }
}

#[cfg(test)]
mod tests;
