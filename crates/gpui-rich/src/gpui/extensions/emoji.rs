//! Built-in UTF-8 emoji extension providing:
//!
//! * **`/emoji` insert menu**: registers a slash completion item dispatching the typed
//!   [`OpenEmojiPicker`] command, which opens a Layer A caret-anchored emoji grid overlay with
//!   live search, category tabs, and full keyboard (`↑↓←→`, `Tab`/`Enter`, `Esc`) and pointer
//!   selection.
//! * **`:emojiname` completion menu**: registers a prefix completion provider matching all
//!   official Unicode emoji shortcodes, display names, and aliases with MRU recency ranking.
//!
//! All emoji insertions route strictly through [`RichCommand::InsertText`] via
//! [`RichDocumentView::dispatch_command`]. On Linux systems where `Noto Color Emoji` is shipped
//! as a COLRv1 font (unsupported by GPUI's `swash` rasterizer), an internal COLRv1 rasterizer
//! renders shaped color emoji glyphs on demand via `skrifa` + `tiny-skia`.

use crate::gpui::color_glyphs::render_emoji_element;
use crate::gpui::completion::{
    CompletionAccept, CompletionAcceptContext, CompletionBlockScope, CompletionDetail,
    CompletionItem, CompletionProvider, CompletionQueryContext, CompletionQueryResult,
    CompletionTrigger, fuzzy_match_label,
};
use crate::gpui::extension::{ExtensionPlugin, ExtensionRegistrationError, ReadCommandOutcome};
use crate::gpui::overlay::{
    OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayKeyAction, OverlayKeyResult,
    OverlayPlacement, OverlaySpec, OverlayZLayer,
};
use crate::gpui::theme::RichTheme;
use crate::gpui::view::RichDocumentView;
use crate::model::command::{ExtensionCommand, ReadOnly, RichCommand};
use crate::model::style::SharedStr;
use gpui_kit::{AnyElement, App, Context, Entity, IntoElement, WeakEntity, Window};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;

/// Layer A overlay identifier for the caret-anchored `/emoji` picker grid.
pub const EMOJI_PICKER_OVERLAY_ID: &str = "gpui_rich.emoji.picker";

const PICKER_COLUMNS: usize = 8;
const PICKER_VISIBLE_ROWS: usize = 5;
const MAX_RECENT_EMOJIS: usize = 16;

/// Semantic grouping aligned with Unicode CLDR emoji groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmojiCategory {
    Smileys,
    People,
    Nature,
    Food,
    Travel,
    Activities,
    Objects,
    Symbols,
    Flags,
}

impl EmojiCategory {
    /// Returns all emoji categories in Unicode CLDR order.
    pub const ALL: [Self; 9] = [
        Self::Smileys,
        Self::People,
        Self::Nature,
        Self::Food,
        Self::Travel,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
    ];

    /// Short tab label used in the `/emoji` picker and completion badges.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Smileys => "Smileys",
            Self::People => "People",
            Self::Nature => "Nature",
            Self::Food => "Food",
            Self::Travel => "Travel",
            Self::Activities => "Activity",
            Self::Objects => "Objects",
            Self::Symbols => "Symbols",
            Self::Flags => "Flags",
        }
    }
}

/// Single UTF-8 emoji entry searchable by shortcode, name, and aliases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiEntry {
    pub glyph: SharedStr,
    pub shortcode: SharedStr,
    pub name: SharedStr,
    pub aliases: Vec<SharedStr>,
    pub category: EmojiCategory,
}

impl EmojiEntry {
    /// Creates an emoji catalog entry.
    pub fn new(
        glyph: impl Into<SharedStr>,
        shortcode: impl Into<SharedStr>,
        name: impl Into<SharedStr>,
        category: EmojiCategory,
    ) -> Self {
        Self {
            glyph: glyph.into(),
            shortcode: shortcode.into(),
            name: name.into(),
            aliases: Vec::new(),
            category,
        }
    }

    /// Attaches additional searchable aliases (for example `"+1"` for `"thumbsup"`).
    pub fn with_aliases(mut self, aliases: impl IntoIterator<Item = impl Into<SharedStr>>) -> Self {
        self.aliases = aliases.into_iter().map(Into::into).collect();
        self
    }
}

/// Typed read-only [`ExtensionCommand`] that opens the caret-anchored `/emoji` insert menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenEmojiPicker;

impl ExtensionCommand for OpenEmojiPicker {
    const ID: &'static str = "gpui_rich.emoji.open_picker";
    type Effect = ReadOnly;
}

/// Snapshot passed to a custom [`EmojiPickerRenderer`] configured on [`EmojiConfig`].
pub struct EmojiPickerSnapshot<'render> {
    pub query: &'render str,
    pub active_category: Option<EmojiCategory>,
    pub selected_index: usize,
    pub scroll_row: usize,
    pub entries: &'render [EmojiEntry],
    pub view: Entity<RichDocumentView>,
    pub theme: &'render RichTheme,
    state: Rc<RefCell<EmojiRuntimeState>>,
}

impl EmojiPickerSnapshot<'_> {
    /// Updates the active emoji search query and schedules a view repaint.
    pub fn set_query(&self, query: impl Into<String>, cx: &mut App) {
        self.state.borrow_mut().picker.set_query(query.into());
        self.view.update(cx, |_, cx| cx.notify());
    }

    /// Switches the active emoji category filter and schedules a view repaint.
    pub fn select_category(&self, category: Option<EmojiCategory>, cx: &mut App) {
        self.state.borrow_mut().picker.set_category(category);
        self.view.update(cx, |_, cx| cx.notify());
    }

    /// Updates the highlighted emoji index inside the filtered entries list.
    pub fn select_index(&self, index: usize, cx: &mut App) {
        let changed = {
            let mut runtime = self.state.borrow_mut();
            if runtime.picker.selected_index != index {
                runtime.picker.selected_index = index;
                true
            } else {
                false
            }
        };
        if changed {
            self.view.update(cx, |_, cx| cx.notify());
        }
    }

    /// Inserts `entry` into the document and closes the emoji picker overlay.
    pub fn pick_entry(&self, entry: &EmojiEntry, cx: &mut App) {
        let state = Rc::clone(&self.state);
        self.view.update(cx, |this, cx| {
            this.remove_overlay(&OverlayId::new(EMOJI_PICKER_OVERLAY_ID), cx);
            insert_emoji_via_command(&state, entry, this, cx);
        });
    }

    /// Dismisses the emoji picker overlay without inserting text.
    pub fn dismiss(&self, cx: &mut App) {
        self.view.update(cx, |this, cx| {
            this.remove_overlay(&OverlayId::new(EMOJI_PICKER_OVERLAY_ID), cx);
        });
    }
}

/// Optional host callback overriding the default emoji picker popover UI.
pub type EmojiPickerRenderer =
    Rc<dyn Fn(&EmojiPickerSnapshot<'_>, &mut Window, &mut App) -> AnyElement>;

/// Configuration for [`EmojiExtension`].
#[derive(Clone)]
pub struct EmojiConfig {
    /// Registers the `/emoji` slash completion item opening the caret emoji picker.
    pub register_slash_completion: bool,
    /// Registers the `:emojiname` prefix completion provider.
    pub register_colon_completion: bool,
    /// Additional custom or extended emoji entries appended to the catalog.
    pub extra_entries: Vec<EmojiEntry>,
    /// When `true`, uses only [`Self::extra_entries`] instead of merging with the built-in catalog.
    pub replace_builtin_catalog: bool,
    /// Optional custom renderer overriding the default emoji picker overlay UI.
    pub picker_renderer: Option<EmojiPickerRenderer>,
}

impl std::fmt::Debug for EmojiConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EmojiConfig")
            .field("register_slash_completion", &self.register_slash_completion)
            .field("register_colon_completion", &self.register_colon_completion)
            .field("extra_entries", &self.extra_entries)
            .field("replace_builtin_catalog", &self.replace_builtin_catalog)
            .field("has_picker_renderer", &self.picker_renderer.is_some())
            .finish()
    }
}

impl Default for EmojiConfig {
    fn default() -> Self {
        Self {
            register_slash_completion: true,
            register_colon_completion: true,
            extra_entries: Vec::new(),
            replace_builtin_catalog: false,
            picker_renderer: None,
        }
    }
}

impl EmojiConfig {
    /// Creates a default [`EmojiConfig`] enabling both `/emoji` and `:emojiname`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enables or disables the `/emoji` slash completion item.
    pub const fn with_slash_completion(mut self, enabled: bool) -> Self {
        self.register_slash_completion = enabled;
        self
    }

    /// Enables or disables the `:emojiname` completion provider.
    pub const fn with_colon_completion(mut self, enabled: bool) -> Self {
        self.register_colon_completion = enabled;
        self
    }

    /// Appends extra emoji entries to the catalog.
    pub fn with_extra_entries(mut self, entries: Vec<EmojiEntry>) -> Self {
        self.extra_entries = entries;
        self
    }

    /// Replaces the built-in catalog entirely with `entries`.
    pub fn with_custom_catalog(mut self, entries: Vec<EmojiEntry>) -> Self {
        self.extra_entries = entries;
        self.replace_builtin_catalog = true;
        self
    }

    /// Installs a custom [`EmojiPickerRenderer`] replacing the default picker popover UI.
    pub fn with_picker_renderer(mut self, renderer: EmojiPickerRenderer) -> Self {
        self.picker_renderer = Some(renderer);
        self
    }
}

/// Built-in UTF-8 emoji [`ExtensionPlugin`] registering [`OpenEmojiPicker`], `/emoji` slash
/// completion, and `:emojiname` shortcode completion onto [`RichDocumentView`].
#[derive(Clone, Debug, Default)]
pub struct EmojiExtension {
    config: EmojiConfig,
}

impl EmojiExtension {
    /// Creates an [`EmojiExtension`] with default configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies custom [`EmojiConfig`] options.
    pub fn with_config(mut self, config: EmojiConfig) -> Self {
        self.config = config;
        self
    }
}

impl ExtensionPlugin for EmojiExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        cx: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        let mut catalog = if self.config.replace_builtin_catalog {
            Vec::new()
        } else {
            default_emoji_catalog()
        };
        catalog.extend(self.config.extra_entries);

        let shared = Rc::new(RefCell::new(EmojiRuntimeState {
            catalog,
            recent_shortcodes: Vec::new(),
            picker: EmojiPickerState::default(),
        }));

        view.register_read_command::<OpenEmojiPicker>(|_command, _context| {
            ReadCommandOutcome::Executed
        })?;

        // Observe `OpenEmojiPicker` execution to mount the Layer A overlay on `view`.
        let open_state = Rc::clone(&shared);
        let picker_renderer = self.config.picker_renderer.clone();
        cx.subscribe_self(move |this, event, cx| {
            if let crate::gpui::view::RichDocumentEvent::CommandExecuted {
                command_id,
                outcome,
                ..
            } = event
                && *command_id == OpenEmojiPicker::ID
                && *outcome == crate::model::command::CommandOutcome::Executed
                && this.policy().editing.enabled
            {
                open_state.borrow_mut().picker.reset();
                let spec = build_emoji_picker_overlay_spec(
                    Rc::clone(&open_state),
                    picker_renderer.clone(),
                );
                this.set_overlay(spec, cx);
            }
        })
        .detach();

        if self.config.register_slash_completion {
            view.register_slash_command(emoji_slash_command())?;
        }
        if self.config.register_colon_completion {
            view.register_completion_provider(EmojiColonCompletionProvider::new(Rc::clone(
                &shared,
            )))?;
        }

        Ok(())
    }
}

impl RichDocumentView {
    /// Installs the built-in UTF-8 emoji extension (`/emoji` insert menu and `:emojiname` completion).
    pub fn install_emoji(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.install_extension(EmojiExtension::new(), cx)
    }

    /// Installs a configured [`EmojiExtension`] onto this view.
    pub fn install_emoji_with(
        &mut self,
        extension: EmojiExtension,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.install_extension(extension, cx)
    }
}

mod picker;
use picker::{
    EmojiPickerState, EmojiRuntimeState, build_emoji_picker_overlay_spec, insert_emoji_via_command,
};

mod suggestions;
use suggestions::{EmojiColonCompletionProvider, emoji_slash_command};

mod catalog;
pub use catalog::default_emoji_catalog;

#[cfg(test)]
mod tests;
