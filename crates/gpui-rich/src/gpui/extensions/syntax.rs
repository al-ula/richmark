//! Built-in GPUI code block and revealed source syntax highlighting extension implementing
//! [`ExtensionPlugin`] and [`ThemedDecorationProvider`], with typed [`SyntaxTheme`] resolution on
//! [`RichTheme`].

use crate::gpui::extension::{ExtensionPlugin, ExtensionRegistrationError};
use crate::gpui::shaper::hsla_to_rgba;
use crate::gpui::theme::RichTheme;
use crate::gpui::view::{RichDocumentView, SourceBlockContext, ThemedDecorationProvider};
use crate::model::decoration::{DecorationContext, DecorationWriter};
#[cfg(feature = "syntect")]
use crate::model::extensions::syntax::SyntectBackend;
use crate::model::extensions::syntax::{
    SourceSyntaxCache, SyntaxHighlightBackend, SyntaxHighlightCache, SyntaxPalette,
    emit_code_block_syntax_decorations,
};
use crate::model::selection::DocumentSelection;
use crate::model::style::RgbaColor;
use gpui_kit::Context;
use std::cell::RefCell;
use std::sync::Arc;

/// Optional typed syntax highlighting palette attached to a [`RichTheme`] via
/// [`RichTheme::with_extension_theme`] or [`RichTheme::set_extension_theme`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxTheme {
    /// Semantic token color palette resolved against highlight names.
    pub palette: SyntaxPalette,
    /// Optional background highlight for the active line in revealed source mode.
    pub active_line: Option<RgbaColor>,
}

impl SyntaxTheme {
    /// Creates a [`SyntaxTheme`] wrapping `palette`.
    pub const fn new(palette: SyntaxPalette) -> Self {
        Self {
            palette,
            active_line: None,
        }
    }

    /// Sets the optional active-line highlight color used in revealed source mode.
    pub const fn with_active_line(mut self, color: Option<RgbaColor>) -> Self {
        self.active_line = color;
        self
    }

    /// Returns any attached [`SyntaxTheme`] on `theme`, falling back to [`Self::from_rich_theme`].
    pub fn resolve(theme: &RichTheme) -> Self {
        if let Some(custom) = theme.extension_theme::<Self>() {
            let mut resolved = custom.clone();
            if resolved.active_line.is_none() {
                resolved.active_line = Some(default_active_line_color(theme));
            }
            return resolved;
        }
        Self::from_rich_theme(theme)
    }

    /// Derives default light or dark syntax highlighting colors from `theme`.
    pub fn from_rich_theme(theme: &RichTheme) -> Self {
        Self {
            palette: if theme.is_dark() {
                SyntaxPalette::dark()
            } else {
                SyntaxPalette::light()
            },
            active_line: Some(default_active_line_color(theme)),
        }
    }
}

fn default_active_line_color(theme: &RichTheme) -> RgbaColor {
    let mut color = theme.ui.item_hover_background;
    if color.a <= 0.0 {
        color = theme.canvas.muted_text.alpha(0.08);
    } else {
        color = color.alpha(color.a.min(0.45));
    }
    hsla_to_rgba(color)
}

struct ThemedSyntaxDecorationProvider {
    backend: Arc<dyn SyntaxHighlightBackend>,
    block_cache: RefCell<SyntaxHighlightCache>,
    source_cache: RefCell<SourceSyntaxCache>,
    source_language: Option<String>,
    source_line_numbers: bool,
    source_active_line_highlight: bool,
}

impl ThemedDecorationProvider for ThemedSyntaxDecorationProvider {
    fn collect_decorations(
        &self,
        context: &DecorationContext<'_>,
        theme: &RichTheme,
        source: Option<&SourceBlockContext<'_>>,
        writer: &mut DecorationWriter<'_>,
    ) {
        let syntax_theme = SyntaxTheme::resolve(theme);
        if let Some(source) = source
            && source.source_revealed
        {
            if self.source_line_numbers {
                writer.set_gutter_label((source.line_index + 1).to_string());
            }
            if self.source_active_line_highlight
                && matches!(
                    context.selection,
                    Some(DocumentSelection::Text { focus, .. })
                        if focus.leaf_block_id() == Some(context.block.id)
                )
                && let Some(active_line) = syntax_theme.active_line
            {
                writer.set_block_highlight(active_line);
            }
            if let Some(language) = self.source_language.as_deref() {
                let mut cache = self.source_cache.borrow_mut();
                cache.emit_line_decorations(
                    source.buffer,
                    language,
                    source.line_byte_range.clone(),
                    self.backend.as_ref(),
                    &syntax_theme.palette,
                    writer,
                );
            }
            return;
        }

        let mut cache = self.block_cache.borrow_mut();
        emit_code_block_syntax_decorations(
            context,
            self.backend.as_ref(),
            &mut cache,
            &syntax_theme.palette,
            writer,
        );
    }
}

/// Built-in GPUI [`ExtensionPlugin`] attaching theme-aware code block and optional revealed-source
/// syntax highlighting to a [`RichDocumentView`].
pub struct SyntaxHighlightExtension {
    backend: Arc<dyn SyntaxHighlightBackend>,
    cache_capacity: usize,
    source_language: Option<String>,
    source_line_numbers: bool,
    source_active_line_highlight: bool,
}

impl SyntaxHighlightExtension {
    /// Creates a syntax highlighting extension backed by a custom [`SyntaxHighlightBackend`].
    pub fn new(backend: Arc<dyn SyntaxHighlightBackend>) -> Self {
        Self {
            backend,
            cache_capacity: 256,
            source_language: None,
            source_line_numbers: false,
            source_active_line_highlight: false,
        }
    }

    /// Creates a syntax highlighting extension powered by the built-in [`SyntectBackend`].
    #[cfg(feature = "syntect")]
    #[cfg_attr(docsrs, doc(cfg(feature = "syntect")))]
    pub fn syntect() -> Self {
        Self::new(Arc::new(SyntectBackend::new()))
    }

    /// Overrides the maximum number of code blocks cached in memory.
    pub fn with_cache_capacity(mut self, capacity: usize) -> Self {
        self.cache_capacity = capacity.max(1);
        self
    }

    /// Enables whole-buffer syntax highlighting, line numbers, and active-line highlight in
    /// revealed source mode using `language` (for example `"markdown"`).
    pub fn with_source_language(mut self, language: impl Into<String>) -> Self {
        self.source_language = Some(language.into());
        self.source_line_numbers = true;
        self.source_active_line_highlight = true;
        self
    }

    /// Controls whether line numbers are emitted in the decoration gutter in revealed source mode.
    pub const fn with_source_line_numbers(mut self, enabled: bool) -> Self {
        self.source_line_numbers = enabled;
        self
    }

    /// Controls whether the line containing the active caret is highlighted in revealed source mode.
    pub const fn with_source_active_line_highlight(mut self, enabled: bool) -> Self {
        self.source_active_line_highlight = enabled;
        self
    }
}

impl ExtensionPlugin for SyntaxHighlightExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        _cx: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        view.add_themed_decoration_provider(ThemedSyntaxDecorationProvider {
            backend: self.backend,
            block_cache: RefCell::new(SyntaxHighlightCache::new(self.cache_capacity)),
            source_cache: RefCell::new(SourceSyntaxCache::new()),
            source_language: self.source_language,
            source_line_numbers: self.source_line_numbers,
            source_active_line_highlight: self.source_active_line_highlight,
        });
        Ok(())
    }
}

impl RichDocumentView {
    /// Installs the built-in `syntect`-backed code block syntax highlighting extension.
    #[cfg(feature = "syntect")]
    #[cfg_attr(docsrs, doc(cfg(feature = "syntect")))]
    pub fn install_syntax_highlighting(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.install_syntax_highlighting_with(SyntaxHighlightExtension::syntect(), cx)
    }

    /// Installs a configured [`SyntaxHighlightExtension`] onto this view.
    pub fn install_syntax_highlighting_with(
        &mut self,
        extension: SyntaxHighlightExtension,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.install_extension(extension, cx)
    }
}
