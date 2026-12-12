//! Provider trait and synchronous query/acceptance context types for Layer B completion.

use super::{
    CompletionAcceptKeys, CompletionBlockScope, CompletionItem, CompletionSessionId,
    CompletionTrigger, CompletionTriggerKind,
};
use crate::gpui::view::RichDocumentView;
use crate::model::block::{BlockId, BlockKind, Document};
use crate::model::selection::DocumentSelection;
use gpui_kit::{App, WeakEntity};

/// Context passed synchronously to [`CompletionProvider::query`].
pub struct CompletionQueryContext<'doc> {
    pub(crate) session_id: CompletionSessionId,
    pub(crate) query_revision: u64,
    pub(crate) block_id: BlockId,
    pub(crate) block_kind: &'doc BlockKind,
    pub(crate) trigger: CompletionTriggerKind,
    pub(crate) query: &'doc str,
    pub(crate) trigger_start: usize,
    pub(crate) caret_offset: usize,
    pub(crate) document: &'doc Document,
    pub(crate) selection: Option<&'doc DocumentSelection>,
    pub(crate) source_text: Option<&'doc str>,
}

impl<'doc> CompletionQueryContext<'doc> {
    /// Returns the monotonic identifier for the active completion session.
    pub const fn session_id(&self) -> CompletionSessionId {
        self.session_id
    }

    /// Returns the query revision within the active session.
    pub const fn query_revision(&self) -> u64 {
        self.query_revision
    }

    /// Returns the block where completion was triggered.
    pub const fn block_id(&self) -> BlockId {
        self.block_id
    }

    /// Borrows the triggering block's [`BlockKind`].
    pub const fn block_kind(&self) -> &'doc BlockKind {
        self.block_kind
    }

    /// Borrows the resolved [`CompletionTriggerKind`].
    pub const fn trigger(&self) -> &CompletionTriggerKind {
        &self.trigger
    }

    /// Returns the typed query text following the trigger prefix.
    pub const fn query(&self) -> &'doc str {
        self.query
    }

    /// Returns the UTF-8 byte offset where the trigger started.
    pub const fn trigger_start(&self) -> usize {
        self.trigger_start
    }

    /// Returns the UTF-8 byte offset of the active caret.
    pub const fn caret_offset(&self) -> usize {
        self.caret_offset
    }

    /// Borrows the current [`Document`].
    pub const fn document(&self) -> &'doc Document {
        self.document
    }

    /// Borrows the active [`DocumentSelection`], if any.
    pub const fn selection(&self) -> Option<&'doc DocumentSelection> {
        self.selection
    }

    /// Borrows the backing source buffer text when the editor runs in source-backed mode.
    pub const fn source_text(&self) -> Option<&'doc str> {
        self.source_text
    }

    /// Returns `true` when non-whitespace prose precedes the trigger on the same line.
    pub fn is_inline_trigger(&self) -> bool {
        let Some(inline) = self.block_kind.inline_content() else {
            return false;
        };
        let Some(before_trigger) = inline.text.get(..self.trigger_start) else {
            return false;
        };
        let line_start = before_trigger.rfind('\n').map_or(0, |index| index + 1);
        before_trigger
            .get(line_start..)
            .is_some_and(|prefix| prefix.chars().any(|character| !character.is_whitespace()))
    }
}

/// Synchronous result returned by [`CompletionProvider::query`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum CompletionQueryResult {
    /// Complete synchronous item list.
    Ready(Vec<CompletionItem>),
    /// Immediate items plus loading state while an asynchronous task calls
    /// [`RichDocumentView::update_completion_items`].
    Pending { initial: Vec<CompletionItem> },
}

/// Read-only notification context passed to [`CompletionProvider::on_accept`] after the accepted
/// command has executed through [`RichDocumentView::dispatch_command`].
pub struct CompletionAcceptContext<'accept> {
    pub(crate) session_id: CompletionSessionId,
    pub(crate) block_id: BlockId,
    pub(crate) trigger: &'accept CompletionTriggerKind,
    pub(crate) item: &'accept CompletionItem,
}

impl<'accept> CompletionAcceptContext<'accept> {
    /// Returns the accepted completion session identifier.
    pub const fn session_id(&self) -> CompletionSessionId {
        self.session_id
    }

    /// Returns the block where completion was accepted.
    pub const fn block_id(&self) -> BlockId {
        self.block_id
    }

    /// Borrows the trigger kind that activated the completion session.
    pub const fn trigger(&self) -> &'accept CompletionTriggerKind {
        self.trigger
    }

    /// Borrows the accepted [`CompletionItem`].
    pub const fn item(&self) -> &'accept CompletionItem {
        self.item
    }
}

/// Provider supplying caret completion or action menu candidates.
pub trait CompletionProvider: 'static {
    /// Stable dot-namespaced identifier (for example `"gpui_rich.mermaid.slash"`).
    fn id(&self) -> &'static str;

    /// Trigger rules that activate this provider.
    fn triggers(&self) -> &[CompletionTrigger];

    /// Block scope filter where this provider is eligible.
    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::All
    }

    /// Priority tie-breaker when merging multiple providers on the same trigger (higher first).
    fn priority(&self) -> i32 {
        0
    }

    /// Acceptance key policy for sessions driven by this provider.
    fn accept_keys(&self) -> CompletionAcceptKeys {
        CompletionAcceptKeys::TabOrEnter
    }

    /// Optional header title displayed at the top of the completion menu.
    fn header_title(&self) -> Option<&str> {
        None
    }

    /// Optional query-dependent header title (for example subcommand breadcrumbs).
    fn header_title_for(&self, _context: &CompletionQueryContext<'_>) -> Option<String> {
        self.header_title().map(str::to_owned)
    }

    /// Evaluates completion items synchronously, optionally spawning an async task targeting
    /// `(context.session_id, context.query_revision)` via `view`.
    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        view: WeakEntity<RichDocumentView>,
        cx: &mut App,
    ) -> CompletionQueryResult;

    /// Read-only post-accept hook invoked after an item from this provider executed cleanly
    /// through the command dispatcher (useful for updating provider-internal recency state).
    fn on_accept(&self, _context: &CompletionAcceptContext<'_>) {}
}
