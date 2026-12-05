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

/// Registers default cross-platform keybindings scoped to [`RICH_DOCUMENT_KEY_CONTEXT`].
pub fn register_default_keybindings(cx: &mut App) {
    let context = Some(RICH_DOCUMENT_KEY_CONTEXT);
    let mut bindings = vec![
        KeyBinding::new("escape", ClearSelection, context),
        KeyBinding::new("ctrl-space", TriggerCompletion, context),
        KeyBinding::new("left", MoveLeft, context),
        KeyBinding::new("right", MoveRight, context),
        KeyBinding::new("up", MoveUp, context),
        KeyBinding::new("down", MoveDown, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("shift-up", SelectUp, context),
        KeyBinding::new("shift-down", SelectDown, context),
        KeyBinding::new("home", MoveLineStart, context),
        KeyBinding::new("end", MoveLineEnd, context),
        KeyBinding::new("shift-home", SelectLineStart, context),
        KeyBinding::new("shift-end", SelectLineEnd, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("pagedown", PageDown, context),
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("enter", Enter, context),
        KeyBinding::new("shift-enter", SoftBreak, context),
        KeyBinding::new("tab", Indent, context),
        KeyBinding::new("shift-tab", Outdent, context),
    ];

    // Use runtime platform detection so WebAssembly builds match the browser host OS.
    if cx.platform_info().is_mac() {
        bindings.extend([
            KeyBinding::new("cmd-c", Copy, context),
            KeyBinding::new("cmd-x", Cut, context),
            KeyBinding::new("cmd-v", Paste, context),
            KeyBinding::new("cmd-shift-v", PastePlainText, context),
            KeyBinding::new("cmd-a", SelectAll, context),
            KeyBinding::new("cmd-=", ZoomIn, context),
            KeyBinding::new("cmd--", ZoomOut, context),
            KeyBinding::new("cmd-0", ZoomReset, context),
            KeyBinding::new("cmd-z", Undo, context),
            KeyBinding::new("cmd-shift-z", Redo, context),
            KeyBinding::new("cmd-y", Redo, context),
            KeyBinding::new("cmd-b", ToggleBold, context),
            KeyBinding::new("cmd-i", ToggleItalic, context),
            KeyBinding::new("cmd-u", ToggleUnderline, context),
            KeyBinding::new("cmd-e", ToggleInlineCode, context),
            KeyBinding::new("cmd-shift-x", ToggleStrikethrough, context),
            KeyBinding::new("cmd-\\", ClearFormatting, context),
            KeyBinding::new("cmd-shift-.", IncreaseFontSize, context),
            KeyBinding::new("cmd-shift-,", DecreaseFontSize, context),
            KeyBinding::new("cmd-alt-1", SetHeading1, context),
            KeyBinding::new("cmd-alt-2", SetHeading2, context),
            KeyBinding::new("cmd-alt-3", SetHeading3, context),
            KeyBinding::new("cmd-alt-0", SetParagraph, context),
            KeyBinding::new("cmd-shift-8", ToggleBulletList, context),
            KeyBinding::new("cmd-shift-7", ToggleOrderedList, context),
            KeyBinding::new("cmd-shift-9", ToggleChecklist, context),
            KeyBinding::new("cmd-enter", ExitBlock, context),
            KeyBinding::new("cmd-shift-l", AlignLeft, context),
            KeyBinding::new("cmd-shift-e", AlignCenter, context),
            KeyBinding::new("cmd-shift-r", AlignRight, context),
            KeyBinding::new("cmd-shift-j", AlignJustify, context),
            KeyBinding::new("alt-left", MoveWordLeft, context),
            KeyBinding::new("alt-right", MoveWordRight, context),
            KeyBinding::new("alt-shift-left", SelectWordLeft, context),
            KeyBinding::new("alt-shift-right", SelectWordRight, context),
            KeyBinding::new("cmd-left", MoveLineStart, context),
            KeyBinding::new("cmd-right", MoveLineEnd, context),
            KeyBinding::new("cmd-shift-left", SelectLineStart, context),
            KeyBinding::new("cmd-shift-right", SelectLineEnd, context),
            KeyBinding::new("cmd-up", MoveDocStart, context),
            KeyBinding::new("cmd-down", MoveDocEnd, context),
            KeyBinding::new("cmd-shift-up", SelectDocStart, context),
            KeyBinding::new("cmd-shift-down", SelectDocEnd, context),
            KeyBinding::new("alt-backspace", BackspaceWord, context),
            KeyBinding::new("alt-delete", DeleteWord, context),
        ]);
    } else {
        bindings.extend([
            KeyBinding::new("ctrl-c", Copy, context),
            KeyBinding::new("ctrl-x", Cut, context),
            KeyBinding::new("ctrl-v", Paste, context),
            KeyBinding::new("ctrl-shift-v", PastePlainText, context),
            KeyBinding::new("ctrl-a", SelectAll, context),
            KeyBinding::new("ctrl-=", ZoomIn, context),
            KeyBinding::new("ctrl--", ZoomOut, context),
            KeyBinding::new("ctrl-0", ZoomReset, context),
            KeyBinding::new("ctrl-z", Undo, context),
            KeyBinding::new("ctrl-shift-z", Redo, context),
            KeyBinding::new("ctrl-y", Redo, context),
            KeyBinding::new("ctrl-b", ToggleBold, context),
            KeyBinding::new("ctrl-i", ToggleItalic, context),
            KeyBinding::new("ctrl-u", ToggleUnderline, context),
            KeyBinding::new("ctrl-e", ToggleInlineCode, context),
            KeyBinding::new("ctrl-shift-x", ToggleStrikethrough, context),
            KeyBinding::new("ctrl-\\", ClearFormatting, context),
            KeyBinding::new("ctrl-shift-.", IncreaseFontSize, context),
            KeyBinding::new("ctrl-shift-,", DecreaseFontSize, context),
            KeyBinding::new("ctrl-alt-1", SetHeading1, context),
            KeyBinding::new("ctrl-alt-2", SetHeading2, context),
            KeyBinding::new("ctrl-alt-3", SetHeading3, context),
            KeyBinding::new("ctrl-alt-0", SetParagraph, context),
            KeyBinding::new("ctrl-shift-8", ToggleBulletList, context),
            KeyBinding::new("ctrl-shift-7", ToggleOrderedList, context),
            KeyBinding::new("ctrl-shift-9", ToggleChecklist, context),
            KeyBinding::new("ctrl-enter", ExitBlock, context),
            KeyBinding::new("ctrl-shift-l", AlignLeft, context),
            KeyBinding::new("ctrl-shift-e", AlignCenter, context),
            KeyBinding::new("ctrl-shift-r", AlignRight, context),
            KeyBinding::new("ctrl-shift-j", AlignJustify, context),
            KeyBinding::new("ctrl-left", MoveWordLeft, context),
            KeyBinding::new("ctrl-right", MoveWordRight, context),
            KeyBinding::new("ctrl-shift-left", SelectWordLeft, context),
            KeyBinding::new("ctrl-shift-right", SelectWordRight, context),
            KeyBinding::new("ctrl-home", MoveDocStart, context),
            KeyBinding::new("ctrl-end", MoveDocEnd, context),
            KeyBinding::new("ctrl-shift-home", SelectDocStart, context),
            KeyBinding::new("ctrl-shift-end", SelectDocEnd, context),
            KeyBinding::new("ctrl-backspace", BackspaceWord, context),
            KeyBinding::new("ctrl-delete", DeleteWord, context),
        ]);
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
