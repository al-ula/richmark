//! GPUI actions, default keybindings, host events, and auxiliary view state types.

use super::*;

/// GPUI keymap context attached to [`RichDocumentView`].
pub const RICH_DOCUMENT_KEY_CONTEXT: &str = "RichDocument";

actions!(
    rich_document,
    [
        Copy,
        Cut,
        Paste,
        PastePlainText,
        SelectAll,
        ClearSelection,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ToggleDebugOverlay,
        Undo,
        Redo,
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        MoveWordLeft,
        MoveWordRight,
        SelectWordLeft,
        SelectWordRight,
        MoveLineStart,
        MoveLineEnd,
        SelectLineStart,
        SelectLineEnd,
        MoveDocStart,
        MoveDocEnd,
        SelectDocStart,
        SelectDocEnd,
        PageUp,
        PageDown,
        Backspace,
        Delete,
        BackspaceWord,
        DeleteWord,
        Enter,
        ExitBlock,
        SoftBreak,
        Indent,
        Outdent,
        ToggleBold,
        ToggleItalic,
        ToggleUnderline,
        ToggleStrikethrough,
        ToggleInlineCode,
        ToggleSuperscript,
        ToggleSubscript,
        SetHeading1,
        SetHeading2,
        SetHeading3,
        SetParagraph,
        ToggleBulletList,
        ToggleOrderedList,
        ToggleChecklist,
        ToggleBlockquote,
        ToggleCodeBlock,
        InsertHorizontalRule,
        AlignLeft,
        AlignCenter,
        AlignRight,
        AlignJustify,
        ClearFormatting,
        IncreaseFontSize,
        DecreaseFontSize,
        InsertTableRowAbove,
        InsertTableRowBelow,
        DeleteTableRow,
        InsertTableColumnBefore,
        InsertTableColumnAfter,
        DeleteTableColumn,
        MergeTableCells,
        SplitTableCell,
        TriggerCompletion,
    ]
);

/// Static metadata and action constructor for a [`RichDocumentView`] keybinding.
#[derive(Clone, Copy)]
pub struct RichDocumentKeybindingSpec {
    /// Stable action identifier (for example `"rich_document::ToggleBold"`).
    pub action_id: &'static str,
    /// Concise human-readable action label.
    pub label: &'static str,
    /// Logical group name (`"Editing"`, `"Formatting"`, `"Navigation"`, or `"Tables"`).
    pub group: &'static str,
    /// Subgroup label within [`Self::group`].
    pub section: &'static str,
    /// Default keystroke chords for the target platform (empty when unbound by default).
    pub default_keys: &'static [&'static str],
    /// Constructs a boxed GPUI [`gpui_kit::Action`] instance for keymap registration.
    pub build_action: fn() -> Box<dyn gpui_kit::Action>,
}

macro_rules! doc_key_spec {
    ($is_mac:expr, $action:ident, $label:expr, $group:expr, $section:expr, $mac:expr, $other:expr) => {
        RichDocumentKeybindingSpec {
            action_id: concat!("rich_document::", stringify!($action)),
            label: $label,
            group: $group,
            section: $section,
            default_keys: if $is_mac { $mac } else { $other },
            build_action: || Box::new($action),
        }
    };
}

/// Returns the catalog of [`RichDocumentView`] actions and their platform default keybindings.
pub fn default_keybinding_specs(is_mac: bool) -> Vec<RichDocumentKeybindingSpec> {
    vec![
        // Editing: History & Clipboard
        doc_key_spec!(
            is_mac,
            Undo,
            "Undo",
            "Editing",
            "History & Clipboard",
            &["cmd-z"],
            &["ctrl-z"]
        ),
        doc_key_spec!(
            is_mac,
            Redo,
            "Redo",
            "Editing",
            "History & Clipboard",
            &["cmd-shift-z", "cmd-y"],
            &["ctrl-shift-z", "ctrl-y"]
        ),
        doc_key_spec!(
            is_mac,
            Copy,
            "Copy",
            "Editing",
            "History & Clipboard",
            &["cmd-c"],
            &["ctrl-c"]
        ),
        doc_key_spec!(
            is_mac,
            Cut,
            "Cut",
            "Editing",
            "History & Clipboard",
            &["cmd-x"],
            &["ctrl-x"]
        ),
        doc_key_spec!(
            is_mac,
            Paste,
            "Paste",
            "Editing",
            "History & Clipboard",
            &["cmd-v"],
            &["ctrl-v"]
        ),
        doc_key_spec!(
            is_mac,
            PastePlainText,
            "Paste Plain Text",
            "Editing",
            "History & Clipboard",
            &["cmd-shift-v"],
            &["ctrl-shift-v"]
        ),
        doc_key_spec!(
            is_mac,
            SelectAll,
            "Select All",
            "Editing",
            "History & Clipboard",
            &["cmd-a"],
            &["ctrl-a"]
        ),
        doc_key_spec!(
            is_mac,
            ClearSelection,
            "Clear Selection",
            "Editing",
            "History & Clipboard",
            &["escape"],
            &["escape"]
        ),
        doc_key_spec!(
            is_mac,
            TriggerCompletion,
            "Trigger Completion",
            "Editing",
            "History & Clipboard",
            &["ctrl-space"],
            &["ctrl-space"]
        ),
        // Editing: Input & Deletion
        doc_key_spec!(
            is_mac,
            Backspace,
            "Backspace",
            "Editing",
            "Input & Deletion",
            &["backspace"],
            &["backspace"]
        ),
        doc_key_spec!(
            is_mac,
            Delete,
            "Delete",
            "Editing",
            "Input & Deletion",
            &["delete"],
            &["delete"]
        ),
        doc_key_spec!(
            is_mac,
            BackspaceWord,
            "Delete Word Backward",
            "Editing",
            "Input & Deletion",
            &["alt-backspace"],
            &["ctrl-backspace"]
        ),
        doc_key_spec!(
            is_mac,
            DeleteWord,
            "Delete Word Forward",
            "Editing",
            "Input & Deletion",
            &["alt-delete"],
            &["ctrl-delete"]
        ),
        doc_key_spec!(
            is_mac,
            Enter,
            "New Paragraph",
            "Editing",
            "Input & Deletion",
            &["enter"],
            &["enter"]
        ),
        doc_key_spec!(
            is_mac,
            SoftBreak,
            "Soft Line Break",
            "Editing",
            "Input & Deletion",
            &["shift-enter"],
            &["shift-enter"]
        ),
        doc_key_spec!(
            is_mac,
            ExitBlock,
            "Exit Block",
            "Editing",
            "Input & Deletion",
            &["cmd-enter"],
            &["ctrl-enter"]
        ),
        doc_key_spec!(
            is_mac,
            Indent,
            "Indent",
            "Editing",
            "Input & Deletion",
            &["tab"],
            &["tab"]
        ),
        doc_key_spec!(
            is_mac,
            Outdent,
            "Outdent",
            "Editing",
            "Input & Deletion",
            &["shift-tab"],
            &["shift-tab"]
        ),
        // Formatting: Inline Styles
        doc_key_spec!(
            is_mac,
            ToggleBold,
            "Bold",
            "Formatting",
            "Inline Styles",
            &["cmd-b"],
            &["ctrl-b"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleItalic,
            "Italic",
            "Formatting",
            "Inline Styles",
            &["cmd-i"],
            &["ctrl-i"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleUnderline,
            "Underline",
            "Formatting",
            "Inline Styles",
            &["cmd-u"],
            &["ctrl-u"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleStrikethrough,
            "Strikethrough",
            "Formatting",
            "Inline Styles",
            &["cmd-shift-x"],
            &["ctrl-shift-x"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleInlineCode,
            "Inline Code",
            "Formatting",
            "Inline Styles",
            &["cmd-e"],
            &["ctrl-e"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleSuperscript,
            "Superscript",
            "Formatting",
            "Inline Styles",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            ToggleSubscript,
            "Subscript",
            "Formatting",
            "Inline Styles",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            ClearFormatting,
            "Clear Formatting",
            "Formatting",
            "Inline Styles",
            &["cmd-\\"],
            &["ctrl-\\"]
        ),
        doc_key_spec!(
            is_mac,
            IncreaseFontSize,
            "Increase Font Size",
            "Formatting",
            "Inline Styles",
            &["cmd-shift-."],
            &["ctrl-shift-."]
        ),
        doc_key_spec!(
            is_mac,
            DecreaseFontSize,
            "Decrease Font Size",
            "Formatting",
            "Inline Styles",
            &["cmd-shift-,"],
            &["ctrl-shift-,"]
        ),
        // Formatting: Blocks & Lists
        doc_key_spec!(
            is_mac,
            SetHeading1,
            "Heading 1",
            "Formatting",
            "Blocks & Lists",
            &["cmd-alt-1"],
            &["ctrl-alt-1"]
        ),
        doc_key_spec!(
            is_mac,
            SetHeading2,
            "Heading 2",
            "Formatting",
            "Blocks & Lists",
            &["cmd-alt-2"],
            &["ctrl-alt-2"]
        ),
        doc_key_spec!(
            is_mac,
            SetHeading3,
            "Heading 3",
            "Formatting",
            "Blocks & Lists",
            &["cmd-alt-3"],
            &["ctrl-alt-3"]
        ),
        doc_key_spec!(
            is_mac,
            SetParagraph,
            "Paragraph",
            "Formatting",
            "Blocks & Lists",
            &["cmd-alt-0"],
            &["ctrl-alt-0"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleBulletList,
            "Bullet List",
            "Formatting",
            "Blocks & Lists",
            &["cmd-shift-8"],
            &["ctrl-shift-8"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleOrderedList,
            "Ordered List",
            "Formatting",
            "Blocks & Lists",
            &["cmd-shift-7"],
            &["ctrl-shift-7"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleChecklist,
            "Checklist",
            "Formatting",
            "Blocks & Lists",
            &["cmd-shift-9"],
            &["ctrl-shift-9"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleBlockquote,
            "Blockquote",
            "Formatting",
            "Blocks & Lists",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            ToggleCodeBlock,
            "Code Block",
            "Formatting",
            "Blocks & Lists",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            InsertHorizontalRule,
            "Horizontal Rule",
            "Formatting",
            "Blocks & Lists",
            &[],
            &[]
        ),
        // Formatting: Alignment
        doc_key_spec!(
            is_mac,
            AlignLeft,
            "Align Left",
            "Formatting",
            "Alignment",
            &["cmd-shift-l"],
            &["ctrl-shift-l"]
        ),
        doc_key_spec!(
            is_mac,
            AlignCenter,
            "Align Center",
            "Formatting",
            "Alignment",
            &["cmd-shift-e"],
            &["ctrl-shift-e"]
        ),
        doc_key_spec!(
            is_mac,
            AlignRight,
            "Align Right",
            "Formatting",
            "Alignment",
            &["cmd-shift-r"],
            &["ctrl-shift-r"]
        ),
        doc_key_spec!(
            is_mac,
            AlignJustify,
            "Align Justify",
            "Formatting",
            "Alignment",
            &["cmd-shift-j"],
            &["ctrl-shift-j"]
        ),
        // Navigation: Cursor
        doc_key_spec!(
            is_mac,
            MoveLeft,
            "Move Left",
            "Navigation",
            "Cursor",
            &["left"],
            &["left"]
        ),
        doc_key_spec!(
            is_mac,
            MoveRight,
            "Move Right",
            "Navigation",
            "Cursor",
            &["right"],
            &["right"]
        ),
        doc_key_spec!(
            is_mac,
            MoveUp,
            "Move Up",
            "Navigation",
            "Cursor",
            &["up"],
            &["up"]
        ),
        doc_key_spec!(
            is_mac,
            MoveDown,
            "Move Down",
            "Navigation",
            "Cursor",
            &["down"],
            &["down"]
        ),
        doc_key_spec!(
            is_mac,
            MoveWordLeft,
            "Move Word Left",
            "Navigation",
            "Cursor",
            &["alt-left"],
            &["ctrl-left"]
        ),
        doc_key_spec!(
            is_mac,
            MoveWordRight,
            "Move Word Right",
            "Navigation",
            "Cursor",
            &["alt-right"],
            &["ctrl-right"]
        ),
        doc_key_spec!(
            is_mac,
            MoveLineStart,
            "Move to Line Start",
            "Navigation",
            "Cursor",
            &["home", "cmd-left"],
            &["home"]
        ),
        doc_key_spec!(
            is_mac,
            MoveLineEnd,
            "Move to Line End",
            "Navigation",
            "Cursor",
            &["end", "cmd-right"],
            &["end"]
        ),
        doc_key_spec!(
            is_mac,
            MoveDocStart,
            "Move to Document Start",
            "Navigation",
            "Cursor",
            &["cmd-up"],
            &["ctrl-home"]
        ),
        doc_key_spec!(
            is_mac,
            MoveDocEnd,
            "Move to Document End",
            "Navigation",
            "Cursor",
            &["cmd-down"],
            &["ctrl-end"]
        ),
        doc_key_spec!(
            is_mac,
            PageUp,
            "Page Up",
            "Navigation",
            "Cursor",
            &["pageup"],
            &["pageup"]
        ),
        doc_key_spec!(
            is_mac,
            PageDown,
            "Page Down",
            "Navigation",
            "Cursor",
            &["pagedown"],
            &["pagedown"]
        ),
        // Navigation: Selection
        doc_key_spec!(
            is_mac,
            SelectLeft,
            "Select Left",
            "Navigation",
            "Selection",
            &["shift-left"],
            &["shift-left"]
        ),
        doc_key_spec!(
            is_mac,
            SelectRight,
            "Select Right",
            "Navigation",
            "Selection",
            &["shift-right"],
            &["shift-right"]
        ),
        doc_key_spec!(
            is_mac,
            SelectUp,
            "Select Up",
            "Navigation",
            "Selection",
            &["shift-up"],
            &["shift-up"]
        ),
        doc_key_spec!(
            is_mac,
            SelectDown,
            "Select Down",
            "Navigation",
            "Selection",
            &["shift-down"],
            &["shift-down"]
        ),
        doc_key_spec!(
            is_mac,
            SelectWordLeft,
            "Select Word Left",
            "Navigation",
            "Selection",
            &["alt-shift-left"],
            &["ctrl-shift-left"]
        ),
        doc_key_spec!(
            is_mac,
            SelectWordRight,
            "Select Word Right",
            "Navigation",
            "Selection",
            &["alt-shift-right"],
            &["ctrl-shift-right"]
        ),
        doc_key_spec!(
            is_mac,
            SelectLineStart,
            "Select to Line Start",
            "Navigation",
            "Selection",
            &["shift-home", "cmd-shift-left"],
            &["shift-home"]
        ),
        doc_key_spec!(
            is_mac,
            SelectLineEnd,
            "Select to Line End",
            "Navigation",
            "Selection",
            &["shift-end", "cmd-shift-right"],
            &["shift-end"]
        ),
        doc_key_spec!(
            is_mac,
            SelectDocStart,
            "Select to Document Start",
            "Navigation",
            "Selection",
            &["cmd-shift-up"],
            &["ctrl-shift-home"]
        ),
        doc_key_spec!(
            is_mac,
            SelectDocEnd,
            "Select to Document End",
            "Navigation",
            "Selection",
            &["cmd-shift-down"],
            &["ctrl-shift-end"]
        ),
        // Navigation: Viewport
        doc_key_spec!(
            is_mac,
            ZoomIn,
            "Zoom In",
            "Navigation",
            "Viewport",
            &["cmd-="],
            &["ctrl-="]
        ),
        doc_key_spec!(
            is_mac,
            ZoomOut,
            "Zoom Out",
            "Navigation",
            "Viewport",
            &["cmd--"],
            &["ctrl--"]
        ),
        doc_key_spec!(
            is_mac,
            ZoomReset,
            "Reset Zoom",
            "Navigation",
            "Viewport",
            &["cmd-0"],
            &["ctrl-0"]
        ),
        doc_key_spec!(
            is_mac,
            ToggleDebugOverlay,
            "Toggle Debug Overlay",
            "Navigation",
            "Viewport",
            &[],
            &[]
        ),
        // Tables
        doc_key_spec!(
            is_mac,
            InsertTableRowAbove,
            "Insert Row Above",
            "Tables",
            "Rows & Columns",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            InsertTableRowBelow,
            "Insert Row Below",
            "Tables",
            "Rows & Columns",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            DeleteTableRow,
            "Delete Row",
            "Tables",
            "Rows & Columns",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            InsertTableColumnBefore,
            "Insert Column Before",
            "Tables",
            "Rows & Columns",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            InsertTableColumnAfter,
            "Insert Column After",
            "Tables",
            "Rows & Columns",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            DeleteTableColumn,
            "Delete Column",
            "Tables",
            "Rows & Columns",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            MergeTableCells,
            "Merge Cells",
            "Tables",
            "Rows & Columns",
            &[],
            &[]
        ),
        doc_key_spec!(
            is_mac,
            SplitTableCell,
            "Split Cell",
            "Tables",
            "Rows & Columns",
            &[],
            &[]
        ),
    ]
}

/// Registers default cross-platform keybindings scoped to [`RICH_DOCUMENT_KEY_CONTEXT`].
pub fn register_default_keybindings(cx: &mut App) {
    let context_predicate = gpui_kit::KeyBindingContextPredicate::parse(RICH_DOCUMENT_KEY_CONTEXT)
        .ok()
        .map(std::rc::Rc::new);
    let mut bindings = Vec::new();
    // Use runtime platform detection so WebAssembly builds match the browser host OS.
    for spec in default_keybinding_specs(cx.platform_info().is_mac()) {
        for &keystroke in spec.default_keys {
            if let Ok(binding) = KeyBinding::load(
                keystroke,
                (spec.build_action)(),
                context_predicate.clone(),
                false,
                None,
                cx,
            ) {
                bindings.push(binding);
            }
        }
    }
    cx.bind_keys(bindings);
}

/// Identifier returned when registering a [`CommandMiddleware`] on [`RichDocumentView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MiddlewareId(pub(super) u64);

/// Identifier returned when registering a [`DecorationProvider`] or
/// [`ThemedDecorationProvider`] on [`RichDocumentView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DecorationProviderId(pub(super) u64);

/// Source-mode metadata for the current top-level block when a view is backed by a
/// [`crate::model::source::SourceBuffer`].
#[derive(Clone, Debug)]
pub struct SourceBlockContext<'a> {
    /// Authoritative source buffer backing the view.
    pub buffer: &'a crate::model::source::SourceBuffer,
    /// Zero-based line index of the current block inside `buffer.lines()`.
    pub line_index: usize,
    /// UTF-8 byte range of this line inside `buffer.text()`.
    pub line_byte_range: Range<usize>,
    /// Whether raw source syntax is currently revealed (`reveal_source(true)`).
    pub source_revealed: bool,
}

/// GPUI-side [`DecorationProvider`] variant that receives the resolved [`RichTheme`] and optional
/// [`SourceBlockContext`] at prepaint time so ephemeral decorations (such as syntax highlighting)
/// automatically follow light, dark, and host theme changes.
pub trait ThemedDecorationProvider {
    /// Emits transient decorations for `context.block` using `theme` into the checked `writer`.
    fn collect_decorations(
        &self,
        context: &crate::model::decoration::DecorationContext<'_>,
        theme: &RichTheme,
        source: Option<&SourceBlockContext<'_>>,
        writer: &mut crate::model::decoration::DecorationWriter<'_>,
    );
}

pub(crate) enum RegisteredDecorationProvider {
    Plain(Box<dyn DecorationProvider>),
    Themed(Box<dyn ThemedDecorationProvider>),
}

/// Ephemeral IME composition state held on [`RichDocumentView`] outside [`Document`] and [`History`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImePreedit {
    pub block_id: BlockId,
    /// UTF-8 byte range in `block_id` that will be replaced upon composition commit.
    pub replace_range: Range<usize>,
    /// Uncommitted composition text displayed with an inline underline.
    pub text: String,
    /// Selected byte range within [`Self::text`].
    pub selected_range: Range<usize>,
}

/// Identifies a selected inline image displaying drag-resize handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SelectedInlineImage {
    pub block_id: BlockId,
    pub object_id: InlineObjectId,
}

/// Corner handle of a selected inline image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageResizeCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

pub(crate) struct ImageResizeDrag {
    pub block_id: BlockId,
    pub object_id: InlineObjectId,
    pub corner: ImageResizeCorner,
    pub start_canvas_point: Point,
    pub initial_width_pt: f32,
    pub initial_height_pt: f32,
    pub current_width_pt: f32,
    pub current_height_pt: f32,
}

/// Active floating popover anchored to a clicked [`crate::model::inline::InlineObject::SmartChip`].
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveSmartChipPopover {
    pub block_id: BlockId,
    pub object_id: InlineObjectId,
    pub kind: ChipKind,
    pub label: String,
    pub accent: Option<RgbaColor>,
}

pub(crate) struct TableColumnDrag {
    pub table_id: BlockId,
    pub column_index: usize,
    pub start_canvas_x: f32,
    pub initial_divider_x: f32,
    pub current_divider_x: f32,
    pub table_y: f32,
    pub table_height: f32,
    pub initial_widths_px: Vec<f32>,
}

/// Host-observable events emitted by [`RichDocumentView`] via GPUI [`EventEmitter`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RichDocumentEvent {
    /// A hyperlink was activated by user click or programmatic [`RichCommand::OpenLink`].
    LinkActivated { href: String },
    /// A smart chip was clicked by the user.
    SmartChipActivated {
        block_id: BlockId,
        object_id: InlineObjectId,
        kind: ChipKind,
        label: String,
    },
    /// A code block's contents were copied via its built-in Copy button or [`RichCommand::CopyCodeBlock`].
    CodeBlockCopied { block_id: BlockId },
    /// The language label was activated. The host owns any language picker.
    CodeBlockLanguageRequested { block_id: BlockId },
    /// The active selection or caret changed.
    SelectionChanged {
        selection: Option<Box<DocumentSelection>>,
    },
    /// A [`Transaction`] mutated the underlying [`Document`].
    DocumentMutated { change_set: ChangeSet },
    /// The exact source was edited, undone, or redone. Presentation changes do not emit this.
    SourceEdited {
        change: crate::model::source::SourceChangeSet,
    },
    /// The canvas pointer's structured target changed (opt-in on the view).
    HoverChanged { target: Option<HoverTarget> },
    /// A secondary-button press requested a host-owned context menu.
    ContextMenuRequested {
        position: GpuiPoint<Pixels>,
        target: Option<HitTarget>,
    },
    /// The effective scroll offset or zoom changed.
    ViewportChanged {
        scroll_x: f32,
        scroll_y: f32,
        zoom: f32,
    },
    /// Native paths were dropped at a document position. No files have been read.
    FilesDropped {
        paths: Vec<std::path::PathBuf>,
        pos: DocPos,
    },
    /// A [`RichCommand`] completed, no-oped, or was rejected/cancelled in the dispatcher.
    CommandExecuted {
        command_id: &'static str,
        effect: CommandEffectKind,
        resolution: CommandResolution,
        command: RichCommand,
        source: CommandSource,
        outcome: CommandOutcome,
    },
}

impl RichDocumentView {
    /// Opens the full-viewport zoom and pan popup overlay for an inline image.
    pub(crate) fn open_image_zoom_overlay(
        &mut self,
        block_id: BlockId,
        object_id: InlineObjectId,
        cx: &mut Context<Self>,
    ) {
        let Some((asset_id, alt, width_pt, height_pt)) = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.inline_content())
            .and_then(|inline| inline.object_by_id(object_id))
            .and_then(|entry| match &entry.object {
                InlineObject::Image {
                    asset_id,
                    alt,
                    width_pt,
                    height_pt,
                    ..
                } => Some((asset_id.clone(), alt.clone(), *width_pt, *height_pt)),
                _ => None,
            })
        else {
            return;
        };
        let Some(LoadedAsset::Ready(render_image)) = self.asset_cache.get(&asset_id) else {
            return;
        };
        let image = Arc::clone(render_image);
        let native = image.size(0);
        let native_w = native.width.0 as f32;
        let native_h = native.height.0 as f32;
        let intrinsic_size = if native_w > 1.0 && native_h > 1.0 {
            (native_w, native_h)
        } else {
            (
                pt_to_px(width_pt, 1.0).max(16.0),
                pt_to_px(height_pt, 1.0).max(16.0),
            )
        };
        let caption =
            (!alt.trim().is_empty()).then(|| gpui_kit::SharedString::from(alt.trim().to_owned()));
        self.hovered_image = None;

        let overlay_state = Rc::new(std::cell::RefCell::new(
            crate::gpui::overlay::zoom_viewer::ZoomOverlayState::default(),
        ));
        let weak_view = cx.entity().downgrade();
        let dismiss_noop: Rc<dyn Fn()> = Rc::new(|| {});
        crate::gpui::overlay::zoom_viewer::register_media_zoom_overlay(
            self,
            Rc::clone(&overlay_state),
            move |overlay_ctx, _window, _cx| {
                let close_view = weak_view.clone();
                let on_close: crate::gpui::overlay::zoom_viewer::OverlayCloseCallback =
                    Rc::new(move |_window, cx| {
                        if let Some(view) = close_view.upgrade() {
                            view.update(cx, |view, cx| {
                                view.remove_overlay(
                                    &OverlayId::new(
                                        crate::gpui::overlay::zoom_viewer::MEDIA_ZOOM_OVERLAY_ID,
                                    ),
                                    cx,
                                );
                            });
                        }
                    });
                let notify_view = weak_view.clone();
                let on_notify: crate::gpui::overlay::zoom_viewer::OverlayNotifyCallback =
                    Rc::new(move |cx| {
                        if let Some(view) = notify_view.upgrade() {
                            view.update(cx, |_, cx| cx.notify());
                        }
                    });
                crate::gpui::overlay::zoom_viewer::build_zoom_overlay_element(
                    gpui_kit::SharedString::from("Image"),
                    caption.clone(),
                    intrinsic_size,
                    Some(Arc::clone(&image)),
                    overlay_ctx.viewport_bounds,
                    overlay_ctx.theme,
                    Rc::clone(&overlay_state),
                    on_close,
                    on_notify,
                )
            },
            dismiss_noop,
            cx,
        );
    }
}
