//! Layer B: IDE-style caret completion and action menu controller built on top of Layer A
//! anchored overlays ([`crate::gpui::overlay`]).
//!
//! Supports prefix triggers (`/` slash commands, `@` mentions, `:` emoji), word-prefix
//! auto-triggers (such as symbol completion in code blocks), and manual invocation (`Ctrl+Space`),
//! with multi-provider merging, sync-first results with race-free async updates, opt-in side
//! detail cards, opt-in inline ghost-text previews, and atomic Undo acceptance.

use crate::gpui::extension::{ExtensionNamespace, ExtensionRegistrationError};
use crate::gpui::overlay::{
    COMPLETION_MENU_OVERLAY_ID, OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayKeyAction,
    OverlayKeyResult, OverlayPlacement, OverlayRenderContext, OverlaySpec, OverlayZLayer,
};
use crate::gpui::theme::RichTheme;
use crate::gpui::view::RichDocumentView;
use crate::model::block::{BlockId, BlockKind, Document};
use crate::model::command::{CommandEffectKind, CommandOutcome, RichCommand};
use crate::model::inline::InlineObject;
use crate::model::selection::{Affinity, DocumentSelection};
use crate::model::style::SharedStr;
use gpui_kit::base::{Scrollbar, ScrollbarAxis, ScrollbarMode};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, WeakEntity, Window, div, point, px,
};
use std::ops::Range;
use std::rc::Rc;

const DEFAULT_VISIBLE_ROWS: usize = 7;

/// Sizing options for the built-in completion menu.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CompletionMenuConfig {
    pub visible_rows: usize,
    pub width: f32,
}

impl CompletionMenuConfig {
    /// Sets the maximum number of visible rows before scrolling.
    pub const fn with_visible_rows(mut self, visible_rows: usize) -> Self {
        self.visible_rows = visible_rows;
        self
    }

    /// Sets the maximum menu width in logical pixels.
    pub const fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
}

impl Default for CompletionMenuConfig {
    fn default() -> Self {
        Self {
            visible_rows: DEFAULT_VISIBLE_ROWS,
            width: 340.0,
        }
    }
}

/// Identifier returned when registering a [`CompletionProvider`] on [`RichDocumentView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CompletionProviderId(pub(crate) u64);

/// Monotonic identifier for an active completion session, used to reject stale async updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CompletionSessionId(pub u64);

/// Boundary requirement immediately preceding a prefix trigger (such as `/` or `@`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PrefixBoundary {
    /// Only triggers at the start of a block, after a newline, or after whitespace.
    LineStartOrWhitespace,
    /// Only triggers at byte offset 0 of a text-bearing leaf block.
    BlockStartOnly,
    /// Triggers at any character boundary.
    Any,
}

/// Trigger rule activating a [`CompletionProvider`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompletionTrigger {
    /// Fires when the user types `prefix` at `boundary` and tracks the following query text.
    Prefix {
        prefix: SharedStr,
        boundary: PrefixBoundary,
        allow_spaces: bool,
        /// Optional closing delimiter that terminates an earlier `prefix` occurrence on the line.
        closed_by: Option<SharedStr>,
    },
    /// Fires automatically after typing at least `min_chars` contiguous identifier characters.
    WordPrefix { min_chars: usize },
    /// Fires only when explicitly invoked (for example via `Ctrl+Space` or `trigger_completion`).
    Manual,
}

impl CompletionTrigger {
    /// Creates a prefix trigger matching at block start or after whitespace, disallowing spaces.
    pub fn prefix(prefix: impl Into<SharedStr>) -> Self {
        Self::Prefix {
            prefix: prefix.into(),
            boundary: PrefixBoundary::LineStartOrWhitespace,
            allow_spaces: false,
            closed_by: None,
        }
    }

    /// Creates a prefix trigger that allows spaces in the query (for example `@Alice Ch`).
    pub fn prefix_with_spaces(prefix: impl Into<SharedStr>) -> Self {
        Self::Prefix {
            prefix: prefix.into(),
            boundary: PrefixBoundary::LineStartOrWhitespace,
            allow_spaces: true,
            closed_by: None,
        }
    }

    /// Sets the boundary requirement for a [`Self::Prefix`] trigger.
    pub fn with_boundary(mut self, next_boundary: PrefixBoundary) -> Self {
        if let Self::Prefix { boundary, .. } = &mut self {
            *boundary = next_boundary;
        }
        self
    }

    /// Sets an optional closing delimiter for a [`Self::Prefix`] trigger so already-closed
    /// spans earlier on the same line do not match.
    pub fn with_closed_by(mut self, delimiter: impl Into<SharedStr>) -> Self {
        if let Self::Prefix { closed_by, .. } = &mut self {
            *closed_by = Some(delimiter.into());
        }
        self
    }

    /// Creates a word-prefix auto-trigger activating after `min_chars` word characters.
    pub const fn word_prefix(min_chars: usize) -> Self {
        Self::WordPrefix { min_chars }
    }
}

/// Resolved trigger kind active for the current [`CompletionQueryContext`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompletionTriggerKind {
    Prefix(SharedStr),
    WordPrefix,
    Manual,
}

/// Block kinds where a [`CompletionProvider`] is eligible to activate.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum CompletionBlockScope {
    /// Eligible in every text-bearing leaf block.
    #[default]
    All,
    /// Eligible only outside `BlockKind::CodeBlock`.
    ProseOnly,
    /// Eligible only inside `BlockKind::CodeBlock` (optionally filtered case-insensitively by language).
    CodeBlocks { language: Option<SharedStr> },
}

impl CompletionBlockScope {
    /// Returns true when `block_kind` satisfies this scope.
    pub fn matches(&self, block_kind: &BlockKind) -> bool {
        match self {
            Self::All => block_kind.inline_content().is_some(),
            Self::ProseOnly => {
                block_kind.inline_content().is_some() && block_kind.code_block_data().is_none()
            }
            Self::CodeBlocks { language } => {
                let Some(code) = block_kind.code_block_data() else {
                    return false;
                };
                match language {
                    None => true,
                    Some(expected) => code
                        .language
                        .as_deref()
                        .is_some_and(|actual| actual.eq_ignore_ascii_case(expected.as_ref())),
                }
            }
        }
    }
}

/// Policy controlling whether `Tab` and/or `Enter` accept the highlighted completion item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompletionAcceptKeys {
    /// Only `Tab` accepts; `Enter` dismisses and passes through to the document.
    TabOnly,
    /// Both `Tab` and `Enter` accept immediately.
    TabOrEnter,
    /// `Tab` always accepts; `Enter` accepts only after explicit `Up`/`Down` navigation,
    /// otherwise `Enter` dismisses and inserts a normal block split.
    TabOrSelectedEnter,
}

/// Opt-in side detail preview card displayed alongside the completion menu for rich items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionDetail {
    pub title: String,
    pub description: String,
    pub preview: Option<String>,
}

impl CompletionDetail {
    /// Creates a side detail card with a title and description.
    pub fn new(title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            preview: None,
        }
    }

    /// Attaches an optional preview snippet box to the side detail card.
    pub fn with_preview(mut self, preview: impl Into<String>) -> Self {
        self.preview = Some(preview.into());
        self
    }
}

/// Action executed when a [`CompletionItem`] is accepted.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum CompletionAccept {
    /// Replaces the active trigger+query range with plain text.
    ReplaceText(String),
    /// Replaces the active trigger+query range with plain text and immediately re-evaluates
    /// completions so multi-stage flows (such as `/mermaid ` subcommand entry) stay open.
    CompleteInput(String),
    /// Replaces the active trigger+query range with an atomic inline object (such as a `SmartChip`).
    ReplaceWithInlineObject(InlineObject),
    /// Runs a built-in or typed [`crate::model::command::ExtensionCommand`], optionally deleting the
    /// trigger+query range. A trigger-consuming document command must support transaction
    /// planning (built-in insertion and block formatting actions, or a typed extension edit).
    /// Other commands can run without consuming the trigger.
    RunCommand {
        command: RichCommand,
        delete_trigger: bool,
    },
}

impl CompletionAccept {
    /// Creates a plain-text replacement accept action.
    pub fn replace_text(text: impl Into<String>) -> Self {
        Self::ReplaceText(text.into())
    }

    /// Creates a replacement action that keeps the completion session open (for example completing
    /// `/mer` into `/mermaid ` to enter subcommand/argument mode).
    pub fn complete_input(text: impl Into<String>) -> Self {
        Self::CompleteInput(text.into())
    }

    /// Creates an inline-object replacement accept action.
    pub fn replace_inline_object(object: InlineObject) -> Self {
        Self::ReplaceWithInlineObject(object)
    }

    /// Runs `command` after deleting the trigger+query range (default for `/slash` commands).
    pub fn command(command: RichCommand) -> Self {
        Self::RunCommand {
            command,
            delete_trigger: true,
        }
    }

    /// Runs `command` without modifying document text (safe for viewer mode and cancellable dialogs).
    pub fn read_only_command(command: RichCommand) -> Self {
        Self::RunCommand {
            command,
            delete_trigger: false,
        }
    }

    /// Returns true when accepting this item mutates the document.
    pub fn requires_editing(&self) -> bool {
        match self {
            Self::ReplaceText(_) | Self::CompleteInput(_) | Self::ReplaceWithInlineObject(_) => {
                true
            }
            Self::RunCommand {
                command,
                delete_trigger,
            } => *delete_trigger || command.effect() == CommandEffectKind::Edit,
        }
    }
}

/// Single candidate row displayed inside the caret completion menu.
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionItem {
    pub id: SharedStr,
    pub label: String,
    /// Additional searchable aliases matched alongside `label`.
    pub keywords: Vec<String>,
    pub subtitle: Option<String>,
    /// Optional canonical command or syntax hint (for example `"/mermaid flowchart"`).
    pub command_hint: Option<String>,
    pub badge: Option<String>,
    pub category: Option<String>,
    /// Optional leading emoji or glyph icon rendered beside the item label.
    pub icon: Option<SharedStr>,
    /// Character indices within [`Self::label`] highlighted as matched query text.
    pub match_indices: Vec<usize>,
    /// Ranking score (higher sorts first among merged provider candidates).
    pub score: i32,
    /// Opt-in side detail card rendered only while this item is highlighted.
    pub detail: Option<CompletionDetail>,
    /// Opt-in inline ghost-text suffix rendered at the caret while this item is highlighted.
    pub inline_preview: Option<String>,
    pub accept: CompletionAccept,
    /// Optional alternate action executed when accepted specifically with `Tab`
    /// (for example completing `/mermaid ` into subcommand mode while `Enter` executes directly).
    pub tab_accept: Option<CompletionAccept>,
}

impl CompletionItem {
    /// Creates a completion item with `id`, `label`, and `accept` effect.
    pub fn new(
        id: impl Into<SharedStr>,
        label: impl Into<String>,
        accept: CompletionAccept,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            keywords: Vec::new(),
            subtitle: None,
            command_hint: None,
            badge: None,
            category: None,
            icon: None,
            match_indices: Vec::new(),
            score: 0,
            detail: None,
            inline_preview: None,
            accept,
            tab_accept: None,
        }
    }

    /// Sets the secondary inline subtitle shown below the item label.
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets the canonical command or argument syntax hint displayed beside the item.
    pub fn with_command_hint(mut self, command_hint: impl Into<String>) -> Self {
        self.command_hint = Some(command_hint.into());
        self
    }

    /// Sets the right-aligned badge or shortcut pill.
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Adds searchable aliases for standard completion matching.
    pub fn with_keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Sets an optional category label.
    pub fn with_category(mut self, category: impl Into<String>) -> Self {
        self.category = Some(category.into());
        self
    }

    /// Sets an optional leading emoji/glyph icon displayed beside the item label.
    pub fn with_icon(mut self, icon: impl Into<SharedStr>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets matched character indices and ranking score.
    pub fn with_match(mut self, score: i32, match_indices: Vec<usize>) -> Self {
        self.score = score;
        self.match_indices = match_indices;
        self
    }

    /// Sets the opt-in side detail preview card shown when highlighted.
    pub fn with_detail(mut self, detail: CompletionDetail) -> Self {
        self.detail = Some(detail);
        self
    }

    /// Sets the opt-in inline ghost-text suffix painted at the caret when highlighted.
    pub fn with_inline_preview(mut self, suffix: impl Into<String>) -> Self {
        self.inline_preview = Some(suffix.into());
        self
    }

    /// Sets an alternate accept action used when the user presses `Tab`.
    pub fn with_tab_accept(mut self, tab_accept: CompletionAccept) -> Self {
        self.tab_accept = Some(tab_accept);
        self
    }
}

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

mod matching_and_sessions;
pub(crate) use matching_and_sessions::{
    ActiveCompletionSession, CompletionManager, DetectedTrigger, ProviderSlice,
    match_manual_trigger, match_prefix_trigger, match_word_prefix_trigger,
};
pub use matching_and_sessions::{
    CompletionMenuRenderer, CompletionMenuSnapshot, ResolvedCompletionItem,
    fuzzy_match_completion_item, fuzzy_match_label, inline_preview_suffix,
};

mod menu;
pub(crate) use menu::{build_completion_overlay_spec, should_accept_on_key};

mod interaction;

#[cfg(test)]
mod tests;
