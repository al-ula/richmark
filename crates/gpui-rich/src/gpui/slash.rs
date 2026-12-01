//! Unified slash command registry, canonical command schema, loose keyword search, and
//! subcommand/argument completion built on top of [`crate::gpui::completion`].
//!
//! Built-in `gpui-rich` extensions and host applications register [`SlashCommandSpec`] entries
//! onto [`RichDocumentView`] via [`RichDocumentView::register_slash_command`]. A single
//! space-aware `/` completion provider (`"gpui_rich.slash"`) handles:
//!
//! * **Canonical commands** (`/mermaid`, `/table`, `/code`, `/math`, `/emoji`) with aliases and
//!   shorthands.
//! * **Loose keyword and typo-tolerant search** across canonical names, aliases, promoted
//!   subcommands, labels, keywords, and descriptions.
//! * **Subcommands and arguments** (`/mermaid sequence`, `/table 4x5`, `/code rust`,
//!   `/math inline E=mc^2`) with `Tab` completing into argument mode and `Enter` executing.
//! * **Inline awareness** boosting inline-capable commands when `/` is typed mid-sentence.

use crate::gpui::completion::{
    CompletionAccept, CompletionBlockScope, CompletionDetail, CompletionItem, CompletionProvider,
    CompletionQueryContext, CompletionQueryResult, CompletionTrigger, fuzzy_match_label,
    inline_preview_suffix,
};
use crate::gpui::extension::{ExtensionNamespace, ExtensionRegistrationError};
use crate::gpui::view::RichDocumentView;
use crate::model::command::RichCommand;
use crate::model::style::SharedStr;
use gpui_kit::{App, WeakEntity};
use std::cell::RefCell;
use std::rc::Rc;

/// Provider identifier for the unified `/` slash command completion provider.
pub const SLASH_COMMAND_PROVIDER_ID: &str = "gpui_rich.slash";

/// Identifier returned when registering a [`SlashCommandSpec`] on [`RichDocumentView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlashCommandId(pub(crate) u64);

/// Identifier returned when registering a [`SlashPatternMatcher`] on [`RichDocumentView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlashPatternId(pub(crate) u64);

/// Describes how a slash command affects document structure, used to boost inline commands when
/// `/` is triggered mid-sentence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum SlashPlacement {
    /// Inserts inline text or an inline object at the caret without splitting the paragraph.
    Inline,
    /// Inserts a new block (such as a diagram, table, or horizontal rule).
    #[default]
    BlockInsert,
    /// Converts the current block (such as heading, list, quote, or code block).
    BlockTransform,
}

/// Argument value shape for usage hints and built-in argument completion.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SlashArgKind {
    /// Fixed set of allowed values (for example `["header", "plain"]`).
    Enum(Vec<SharedStr>),
    /// Single whitespace-delimited or quoted token (for example `<language>`).
    Token,
    /// Raw remaining text to the end of the slash query (for example `<latex>`).
    Rest,
}

/// Metadata describing a single positional argument on a slash command or subcommand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlashArgSpec {
    pub name: SharedStr,
    pub required: bool,
    pub kind: SlashArgKind,
    pub description: Option<SharedStr>,
}

impl SlashArgSpec {
    /// Creates an optional token argument spec.
    pub fn optional_token(name: impl Into<SharedStr>) -> Self {
        Self {
            name: name.into(),
            required: false,
            kind: SlashArgKind::Token,
            description: None,
        }
    }

    /// Creates a required token argument spec.
    pub fn required_token(name: impl Into<SharedStr>) -> Self {
        Self {
            name: name.into(),
            required: true,
            kind: SlashArgKind::Token,
            description: None,
        }
    }

    /// Creates an optional freeform rest-of-line argument spec.
    pub fn optional_rest(name: impl Into<SharedStr>) -> Self {
        Self {
            name: name.into(),
            required: false,
            kind: SlashArgKind::Rest,
            description: None,
        }
    }

    /// Creates an optional enumerated argument spec.
    pub fn optional_enum<I, S>(name: impl Into<SharedStr>, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedStr>,
    {
        Self {
            name: name.into(),
            required: false,
            kind: SlashArgKind::Enum(values.into_iter().map(Into::into).collect()),
            description: None,
        }
    }

    /// Attaches a short description shown in argument hints.
    pub fn with_description(mut self, description: impl Into<SharedStr>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Formats this argument for usage display (for example `<language>` or `[latex]`).
    pub fn usage_display(&self) -> String {
        if self.required {
            format!("<{}>", self.name)
        } else {
            format!("[{}]", self.name)
        }
    }
}

/// Parsed invocation passed to slash command handlers and dynamic argument completers.
pub struct SlashInvocation<'query> {
    /// Canonical command name (without leading `/`).
    pub command: &'static str,
    /// Matched subcommand name, when a subcommand is active.
    pub subcommand: Option<&'query str>,
    /// Parsed positional arguments (excluding the command and matched subcommand).
    pub args: Vec<String>,
    /// Raw trailing text after the command (or after the matched subcommand).
    pub raw_tail: &'query str,
    /// 0-based index of the argument currently being typed.
    pub active_arg_index: usize,
    /// Partial text of the argument currently being typed (empty after a trailing space).
    pub active_prefix: &'query str,
    /// `true` when the input ends with unquoted whitespace.
    pub has_trailing_space: bool,
    /// `true` when `/` was triggered mid-sentence after non-whitespace prose.
    pub is_inline: bool,
    /// Underlying completion query context.
    pub query_context: &'query CompletionQueryContext<'query>,
}

/// Handler converting a parsed [`SlashInvocation`] into a [`CompletionAccept`] action.
pub type SlashCommandHandler = Rc<dyn Fn(&SlashInvocation<'_>) -> Option<CompletionAccept>>;

/// Dynamic argument completer returning candidate [`CompletionItem`]s for the active argument.
pub type SlashArgCompleter = Rc<dyn Fn(&SlashInvocation<'_>) -> Vec<CompletionItem>>;

/// Pattern matcher for shorthand slash inputs without a leading command name (such as `/4x5`).
pub type SlashPatternMatcher = Rc<dyn Fn(&str, &CompletionQueryContext<'_>) -> Vec<CompletionItem>>;

/// Structured subcommand belonging to a [`SlashCommandSpec`].
#[derive(Clone)]
pub struct SlashSubcommandSpec {
    pub name: SharedStr,
    pub aliases: Vec<SharedStr>,
    pub label: SharedStr,
    pub description: SharedStr,
    pub keywords: Vec<SharedStr>,
    pub badge: Option<SharedStr>,
    pub icon: Option<SharedStr>,
    pub placement: Option<SlashPlacement>,
    pub args: Vec<SlashArgSpec>,
    pub detail: Option<CompletionDetail>,
    /// When `true`, this subcommand also surfaces in root search before a space is typed
    /// (for example `/flowchart` surfacing `Mermaid: Flowchart` as `/mermaid flowchart`).
    pub promote_in_root_search: bool,
    pub arg_completer: Option<SlashArgCompleter>,
    pub handler: SlashCommandHandler,
}

impl SlashSubcommandSpec {
    /// Creates a subcommand backed by a static [`RichCommand`].
    pub fn command(
        name: impl Into<SharedStr>,
        label: impl Into<SharedStr>,
        description: impl Into<SharedStr>,
        command: RichCommand,
    ) -> Self {
        Self::with_handler(
            name,
            label,
            description,
            Rc::new(move |_| Some(CompletionAccept::command(command.clone()))),
        )
    }

    /// Creates a subcommand backed by a custom [`SlashCommandHandler`].
    pub fn with_handler(
        name: impl Into<SharedStr>,
        label: impl Into<SharedStr>,
        description: impl Into<SharedStr>,
        handler: SlashCommandHandler,
    ) -> Self {
        Self {
            name: name.into(),
            aliases: Vec::new(),
            label: label.into(),
            description: description.into(),
            keywords: Vec::new(),
            badge: None,
            icon: None,
            placement: None,
            args: Vec::new(),
            detail: None,
            promote_in_root_search: false,
            arg_completer: None,
            handler,
        }
    }

    /// Adds command aliases (for example `"h2"` on heading subcommand `"2"`).
    pub fn with_aliases<I, S>(mut self, aliases: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedStr>,
    {
        self.aliases = aliases.into_iter().map(Into::into).collect();
        self
    }

    /// Adds loose search keywords for this subcommand.
    pub fn with_keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedStr>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the right-aligned badge.
    pub fn with_badge(mut self, badge: impl Into<SharedStr>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Sets an optional leading icon glyph.
    pub fn with_icon(mut self, icon: impl Into<SharedStr>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Overrides the parent command's placement for this subcommand.
    pub const fn with_placement(mut self, placement: SlashPlacement) -> Self {
        self.placement = Some(placement);
        self
    }

    /// Attaches positional argument definitions.
    pub fn with_args(mut self, args: Vec<SlashArgSpec>) -> Self {
        self.args = args;
        self
    }

    /// Attaches a side detail card shown when highlighted.
    pub fn with_detail(mut self, detail: CompletionDetail) -> Self {
        self.detail = Some(detail);
        self
    }

    /// Controls whether this subcommand surfaces in root `/` search before a space is typed.
    pub const fn promoted(mut self, promote: bool) -> Self {
        self.promote_in_root_search = promote;
        self
    }

    /// Attaches a dynamic argument completer for this subcommand.
    pub fn with_arg_completer(mut self, completer: SlashArgCompleter) -> Self {
        self.arg_completer = Some(completer);
        self
    }

    pub(crate) fn usage_syntax(&self, canonical: &str) -> String {
        if self.args.is_empty() {
            format!("/{canonical} {}", self.name)
        } else {
            let args_text: Vec<String> =
                self.args.iter().map(SlashArgSpec::usage_display).collect();
            format!("/{canonical} {} {}", self.name, args_text.join(" "))
        }
    }
}

/// Complete specification of a canonical slash command registered on [`RichDocumentView`].
#[derive(Clone)]
pub struct SlashCommandSpec {
    pub canonical: &'static str,
    pub aliases: Vec<SharedStr>,
    pub label: SharedStr,
    pub description: SharedStr,
    pub keywords: Vec<SharedStr>,
    pub badge: Option<SharedStr>,
    pub category: Option<SharedStr>,
    pub icon: Option<SharedStr>,
    pub placement: SlashPlacement,
    pub detail: Option<CompletionDetail>,
    pub subcommands: Vec<SlashSubcommandSpec>,
    pub args: Vec<SlashArgSpec>,
    pub arg_completer: Option<SlashArgCompleter>,
    pub handler: SlashCommandHandler,
}

impl SlashCommandSpec {
    /// Creates a slash command backed by a static [`RichCommand`].
    pub fn command(
        canonical: &'static str,
        label: impl Into<SharedStr>,
        description: impl Into<SharedStr>,
        command: RichCommand,
    ) -> Self {
        Self::with_handler(
            canonical,
            label,
            description,
            Rc::new(move |_| Some(CompletionAccept::command(command.clone()))),
        )
    }

    /// Creates a slash command backed by a custom [`SlashCommandHandler`].
    pub fn with_handler(
        canonical: &'static str,
        label: impl Into<SharedStr>,
        description: impl Into<SharedStr>,
        handler: SlashCommandHandler,
    ) -> Self {
        Self {
            canonical,
            aliases: Vec::new(),
            label: label.into(),
            description: description.into(),
            keywords: Vec::new(),
            badge: None,
            category: None,
            icon: None,
            placement: SlashPlacement::BlockInsert,
            detail: None,
            subcommands: Vec::new(),
            args: Vec::new(),
            arg_completer: None,
            handler,
        }
    }

    /// Adds command aliases (for example `["tex", "latex"]` on `"math"`).
    pub fn with_aliases<I, S>(mut self, aliases: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedStr>,
    {
        self.aliases = aliases.into_iter().map(Into::into).collect();
        self
    }

    /// Adds loose search keywords (for example `["diagram", "flowchart", "chart"]`).
    pub fn with_keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedStr>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the right-aligned badge.
    pub fn with_badge(mut self, badge: impl Into<SharedStr>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Sets the category heading used in the menu.
    pub fn with_category(mut self, category: impl Into<SharedStr>) -> Self {
        self.category = Some(category.into());
        self
    }

    /// Sets an optional leading icon glyph.
    pub fn with_icon(mut self, icon: impl Into<SharedStr>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets the command's document placement behavior.
    pub const fn with_placement(mut self, placement: SlashPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Attaches a side detail card shown when highlighted.
    pub fn with_detail(mut self, detail: CompletionDetail) -> Self {
        self.detail = Some(detail);
        self
    }

    /// Attaches structured subcommands.
    pub fn with_subcommands(mut self, subcommands: Vec<SlashSubcommandSpec>) -> Self {
        self.subcommands = subcommands;
        self
    }

    /// Attaches positional argument definitions.
    pub fn with_args(mut self, args: Vec<SlashArgSpec>) -> Self {
        self.args = args;
        self
    }

    /// Attaches a dynamic argument completer.
    pub fn with_arg_completer(mut self, completer: SlashArgCompleter) -> Self {
        self.arg_completer = Some(completer);
        self
    }

    pub(crate) fn accepts_arguments(&self) -> bool {
        !self.subcommands.is_empty() || !self.args.is_empty() || self.arg_completer.is_some()
    }

    pub(crate) fn usage_syntax(&self) -> String {
        if !self.args.is_empty() {
            let args_text: Vec<String> =
                self.args.iter().map(SlashArgSpec::usage_display).collect();
            format!("/{} {}", self.canonical, args_text.join(" "))
        } else if !self.subcommands.is_empty() {
            format!("/{} …", self.canonical)
        } else {
            format!("/{}", self.canonical)
        }
    }
}

impl RichDocumentView {
    /// Registers a canonical [`SlashCommandSpec`] under [`ExtensionNamespace::SlashCommand`].
    ///
    /// Lazily installs the unified `"gpui_rich.slash"` completion provider on first registration.
    pub fn register_slash_command(
        &mut self,
        spec: SlashCommandSpec,
    ) -> Result<SlashCommandId, ExtensionRegistrationError> {
        let id = self
            .completion
            .slash_registry
            .borrow_mut()
            .register_command(spec)?;
        self.ensure_slash_provider_registered();
        Ok(id)
    }

    /// Unregisters a previously registered slash command by handle.
    pub fn unregister_slash_command(&mut self, id: SlashCommandId) -> bool {
        self.completion
            .slash_registry
            .borrow_mut()
            .unregister_command(id)
    }

    /// Unregisters a previously registered slash command by its canonical name.
    pub fn unregister_slash_command_by_name(&mut self, canonical: &str) -> bool {
        self.completion
            .slash_registry
            .borrow_mut()
            .unregister_command_by_name(canonical)
    }

    /// Registers a shorthand slash pattern matcher (such as `/4x5` quick table dimensions).
    pub fn register_slash_pattern(&mut self, matcher: SlashPatternMatcher) -> SlashPatternId {
        let id = self
            .completion
            .slash_registry
            .borrow_mut()
            .register_pattern(matcher);
        self.ensure_slash_provider_registered();
        id
    }

    /// Unregisters a previously registered slash pattern matcher by handle.
    pub fn unregister_slash_pattern(&mut self, id: SlashPatternId) -> bool {
        self.completion
            .slash_registry
            .borrow_mut()
            .unregister_pattern(id)
    }

    fn ensure_slash_provider_registered(&mut self) {
        let already_registered = self
            .completion
            .providers
            .iter()
            .any(|registered| registered.provider.id() == SLASH_COMMAND_PROVIDER_ID);
        if !already_registered {
            let provider =
                SlashRegistryCompletionProvider::new(Rc::clone(&self.completion.slash_registry));
            if let Err(error) = self.completion.register_provider(Rc::new(provider)) {
                eprintln!("rich-gpui: failed to mount unified slash completion provider: {error}");
            }
        }
    }
}

pub(crate) struct SlashRegistryCompletionProvider {
    triggers: [CompletionTrigger; 2],
    state: Rc<RefCell<SlashRegistryState>>,
}

impl SlashRegistryCompletionProvider {
    pub(crate) fn new(state: Rc<RefCell<SlashRegistryState>>) -> Self {
        Self {
            triggers: [
                CompletionTrigger::prefix_with_spaces("/"),
                CompletionTrigger::Manual,
            ],
            state,
        }
    }
}

impl CompletionProvider for SlashRegistryCompletionProvider {
    fn id(&self) -> &'static str {
        SLASH_COMMAND_PROVIDER_ID
    }

    fn triggers(&self) -> &[CompletionTrigger] {
        &self.triggers
    }

    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::ProseOnly
    }

    fn priority(&self) -> i32 {
        20
    }

    fn header_title(&self) -> Option<&str> {
        Some("Slash Commands")
    }

    fn header_title_for(&self, context: &CompletionQueryContext<'_>) -> Option<String> {
        self.state.borrow().header_title_for(context.query())
    }

    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        _view: WeakEntity<RichDocumentView>,
        _cx: &mut App,
    ) -> CompletionQueryResult {
        CompletionQueryResult::Ready(self.state.borrow().query_items(context))
    }
}

pub mod matching;
pub mod parser;
mod provider;

pub use matching::{
    SlashMatchReason, SlashMatchScore, SlashSearchFields, is_within_edit_distance_one,
    score_command_head, score_slash_candidate,
};
pub use parser::{ParsedSlashInput, parse_slash_input};
pub(crate) use provider::SlashRegistryState;

#[cfg(test)]
mod tests;
