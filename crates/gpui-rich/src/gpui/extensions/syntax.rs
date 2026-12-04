//! Built-in GPUI code block and revealed source syntax highlighting extension implementing
//! [`ExtensionPlugin`] and [`ThemedDecorationProvider`], with typed [`SyntaxTheme`] resolution on
//! [`RichTheme`] and non-blocking background highlighting.

use crate::gpui::extension::{ExtensionPlugin, ExtensionRegistrationError, ReadCommandOutcome};
use crate::gpui::shaper::hsla_to_rgba;
use crate::gpui::theme::RichTheme;
use crate::gpui::view::{RichDocumentView, SourceBlockContext, ThemedDecorationProvider};
use crate::model::block::BlockId;
use crate::model::decoration::{DecorationContext, DecorationWriter};
#[cfg(feature = "syntect")]
use crate::model::extensions::syntax::SyntectBackend;
use crate::model::extensions::syntax::{
    SetSourceLanguageCommand, SourceSyntaxCache, SupportedSyntaxLanguagesQuery,
    SyntaxHighlightBackend, SyntaxHighlightCache, SyntaxHighlightStatus,
    SyntaxHighlightStatusQuery, SyntaxPalette, emit_syntax_spans,
};
use crate::model::selection::DocumentSelection;
use crate::model::style::RgbaColor;
use gpui_kit::{AsyncApp, Context, Task, WeakEntity};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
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

struct AsyncSyntaxState {
    warming_up: bool,
    _warmup_task: Option<Task<()>>,
    block_cache: SyntaxHighlightCache,
    source_cache: SourceSyntaxCache,
    source_language: Option<String>,
    in_flight_blocks: HashMap<BlockId, (u64, String, Task<()>)>,
    in_flight_source: Option<(u64, String, Task<()>)>,
}

struct ThemedSyntaxDecorationProvider {
    backend: Arc<dyn SyntaxHighlightBackend>,
    state: Rc<RefCell<AsyncSyntaxState>>,
    async_app: AsyncApp,
    parent_view: WeakEntity<RichDocumentView>,
    source_line_numbers: bool,
    source_active_line_highlight: bool,
}

impl ThemedSyntaxDecorationProvider {
    fn schedule_block_highlight(
        &self,
        block_id: BlockId,
        version: u64,
        language: &str,
        text: &str,
    ) {
        let mut state = self.state.borrow_mut();
        if state
            .in_flight_blocks
            .get(&block_id)
            .is_some_and(|(active_version, _, _)| *active_version == version)
        {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let owned_language = language.to_owned();
        let tracked_language = owned_language.clone();
        let owned_text = text.to_owned();
        let text_len = owned_text.len();
        let state_weak = Rc::downgrade(&self.state);
        let parent_view = self.parent_view.clone();

        let task = self.async_app.spawn(async move |async_app: &mut AsyncApp| {
            async_app.update(|cx| {
                if let Some(view) = parent_view.upgrade() {
                    view.update(cx, |_, cx| cx.notify());
                }
            });
            let lang_for_bg = owned_language.clone();
            let spans = async_app
                .background_executor()
                .spawn(async move { backend.highlight(&lang_for_bg, &owned_text) })
                .await;
            async_app.update(|cx| {
                let Some(state_rc) = state_weak.upgrade() else {
                    return;
                };
                {
                    let mut runtime = state_rc.borrow_mut();
                    runtime
                        .block_cache
                        .insert(block_id, version, owned_language, text_len, spans);
                    if runtime
                        .in_flight_blocks
                        .get(&block_id)
                        .is_some_and(|(active_version, _, _)| *active_version == version)
                    {
                        runtime.in_flight_blocks.remove(&block_id);
                    }
                }
                if let Some(view) = parent_view.upgrade() {
                    view.update(cx, |_, cx| cx.notify());
                }
            });
        });
        state
            .in_flight_blocks
            .insert(block_id, (version, tracked_language, task));
    }

    fn schedule_source_highlight(&self, revision: u64, language: &str, buffer_text: &str) {
        let mut state = self.state.borrow_mut();
        if state
            .in_flight_source
            .as_ref()
            .is_some_and(|(active_revision, _, _)| *active_revision == revision)
        {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let owned_language = language.to_owned();
        let tracked_language = owned_language.clone();
        let owned_text = buffer_text.to_owned();
        let text_len = owned_text.len();
        let state_weak = Rc::downgrade(&self.state);
        let parent_view = self.parent_view.clone();

        let task = self.async_app.spawn(async move |async_app: &mut AsyncApp| {
            async_app.update(|cx| {
                if let Some(view) = parent_view.upgrade() {
                    view.update(cx, |_, cx| cx.notify());
                }
            });
            let lang_for_bg = owned_language.clone();
            let spans = async_app
                .background_executor()
                .spawn(async move { backend.highlight(&lang_for_bg, &owned_text) })
                .await;
            async_app.update(|cx| {
                let Some(state_rc) = state_weak.upgrade() else {
                    return;
                };
                {
                    let mut runtime = state_rc.borrow_mut();
                    runtime
                        .source_cache
                        .insert(revision, owned_language, text_len, spans);
                    if runtime
                        .in_flight_source
                        .as_ref()
                        .is_some_and(|(active_revision, _, _)| *active_revision == revision)
                    {
                        runtime.in_flight_source = None;
                    }
                }
                if let Some(view) = parent_view.upgrade() {
                    view.update(cx, |_, cx| cx.notify());
                }
            });
        });
        state.in_flight_source = Some((revision, tracked_language, task));
    }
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
            let source_language = self.state.borrow().source_language.clone();
            if let Some(language) = source_language.as_deref()
                && !source.line_byte_range.is_empty()
                && !language.trim().is_empty()
            {
                let revision = source.buffer.revision();
                let buffer_text = source.buffer.text();
                let cached = {
                    let state = self.state.borrow();
                    if let Some(spans) =
                        state
                            .source_cache
                            .get_cached(revision, language, buffer_text.len())
                    {
                        SourceSyntaxCache::emit_spans_for_line(
                            spans,
                            source.line_byte_range.clone(),
                            &syntax_theme.palette,
                            writer,
                        );
                        true
                    } else {
                        false
                    }
                };
                if !cached {
                    self.schedule_source_highlight(revision, language, buffer_text);
                }
            }
            return;
        }

        let Some(code) = context.block.kind().code_block_data() else {
            return;
        };
        let Some(language) = code.language.as_deref().map(str::trim) else {
            return;
        };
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

        let cached = {
            let state = self.state.borrow();
            if let Some(spans) = state.block_cache.get_cached(
                context.block.id,
                context.block.version,
                language,
                text.len(),
            ) {
                emit_syntax_spans(spans, &syntax_theme.palette, writer);
                true
            } else {
                false
            }
        };
        if !cached {
            self.schedule_block_highlight(context.block.id, context.block.version, language, text);
        }
    }
}

/// Built-in GPUI [`ExtensionPlugin`] attaching theme-aware, non-blocking code block and optional
/// revealed-source syntax highlighting to a [`RichDocumentView`].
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
        cx: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        let needs_warmup = !self.backend.is_warm();
        let state = Rc::new(RefCell::new(AsyncSyntaxState {
            warming_up: needs_warmup,
            _warmup_task: None,
            block_cache: SyntaxHighlightCache::new(self.cache_capacity),
            source_cache: SourceSyntaxCache::new(),
            source_language: self.source_language,
            in_flight_blocks: HashMap::new(),
            in_flight_source: None,
        }));
        let async_app = cx.to_async();
        let parent_view = cx.entity().downgrade();

        if needs_warmup {
            let warmup_backend = Arc::clone(&self.backend);
            let state_weak = Rc::downgrade(&state);
            let warmup_view = parent_view.clone();
            let warmup_task = async_app.spawn(async move |async_app: &mut AsyncApp| {
                async_app
                    .background_executor()
                    .spawn(async move {
                        warmup_backend.warm_up();
                    })
                    .await;
                async_app.update(|cx| {
                    if let Some(state_rc) = state_weak.upgrade() {
                        let mut runtime = state_rc.borrow_mut();
                        runtime.warming_up = false;
                        runtime._warmup_task = None;
                    }
                    if let Some(view) = warmup_view.upgrade() {
                        view.update(cx, |_, cx| cx.notify());
                    }
                });
            });
            state.borrow_mut()._warmup_task = Some(warmup_task);
        }

        let query_state = Rc::clone(&state);
        view.register_query::<SyntaxHighlightStatusQuery>(move |_, _| {
            let runtime = query_state.borrow();
            let mut pending_languages: Vec<String> = runtime
                .in_flight_blocks
                .values()
                .map(|(_, language, _)| language.clone())
                .chain(
                    runtime
                        .in_flight_source
                        .iter()
                        .map(|(_, language, _)| language.clone()),
                )
                .collect();
            pending_languages.sort();
            pending_languages.dedup();
            SyntaxHighlightStatus {
                warming_up: runtime.warming_up,
                pending_blocks: runtime.in_flight_blocks.len(),
                pending_source: runtime.in_flight_source.is_some(),
                pending_languages,
            }
        })?;

        let languages_backend = Arc::clone(&self.backend);
        view.register_query::<SupportedSyntaxLanguagesQuery>(move |_, _| {
            if languages_backend.is_warm() {
                languages_backend.supported_languages()
            } else {
                Vec::new()
            }
        })?;

        let language_state = Rc::clone(&state);
        view.register_read_command::<SetSourceLanguageCommand>(move |command, _context| {
            let mut runtime = language_state.borrow_mut();
            if runtime.source_language == command.0 {
                return ReadCommandOutcome::NoOp;
            }
            runtime.source_language = command.0.clone();
            runtime.in_flight_source = None;
            ReadCommandOutcome::Executed
        })?;

        view.add_themed_decoration_provider(ThemedSyntaxDecorationProvider {
            backend: self.backend,
            state,
            async_app,
            parent_view,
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
