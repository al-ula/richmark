//! GPUI rendering and interactive editing layer for non-paginated `gpui-rich` documents.
//!
//! Enabled by the default `gpui` feature (built on `gpui-kit 0.10` with `default-features = false`).
//!
//! # Key Components
//!
//! * **View and Framing ([`view`])**: [`RichDocumentView`] hosts the document, command
//!   dispatcher (`dispatch_command` and `dispatch_programmatic_command`), read-only queries
//!   (`query`), `EntityInputHandler` IME support, scrolling, anchored zoom, selection, clipboard,
//!   pointer drag reordering, and file drop targets. [`RichEditor`] wraps a view with `Styled`,
//!   `Disableable`, and `FocusableExt` framing. GPUI actions are scoped to
//!   [`RICH_DOCUMENT_KEY_CONTEXT`] (`"RichDocument"`) with opt-in
//!   [`register_default_keybindings`].
//! * **6-Layer Virtualized Canvas ([`element`])**: [`RichDocumentElement`] paints visible blocks
//!   in strict z-order:
//!   - Layer 0: Canvas backdrop and infinite-length paper sheet (transparent alpha skips fills so
//!     [`RichEditor`] framing shows through).
//!   - Layer 1: Block chrome (table fills/borders, blockquote accent bars, code frames and headers,
//!     rules, list gutters, heading collapse chevrons).
//!   - Layer 2: Selection rectangles, `TableCells` grid highlights, and Layer 2 inline/block
//!     decorations.
//!   - Layer 3: Inline text highlights and rounded inline code pills.
//!   - Layer 4: Foreground glyphs, color emoji, underlines, strikethroughs, smart chips, decoded
//!     images and resize handles, footnote refs, hosted custom renderers, and optional debug
//!     overlays.
//!   - Layer 5: Active caret, ghost text, collaborator carets, reorder/drop guides, and scrollbars.
//!   - Deferred draw pass: Layer A anchored overlays ([`overlay`]) and Layer B completion menus
//!     ([`completion`]) painted outside the document clip mask.
//! * **Shaping and Assets ([`shaper`], [`asset`])**: [`GpuiShaper`] wraps GPUI's
//!   `WindowTextSystem` with cached font resolution and inline object measurement.
//!   [`AssetProvider`] (`MemoryAssetProvider`, `FileAssetProvider`) resolves linked images while
//!   bundled `data:image/...` URIs decode locally.
//! * **Theming ([`theme`])**: [`RichTheme`] separates visual tokens across `canvas`, `paper`,
//!   `blocks`, `ui`, `scrollbar`, and `debug`, supports `gpui_kit::base::Theme` synchronization,
//!   and stores typed per-extension themes via [`RichTheme::extension_theme`].
//! * **Extensibility and Built-In Plugins ([`extension`], [`overlay`], [`completion`], [`emoji`],
//!   [`mermaid`], [`equation`])**: [`ExtensionRegistry`] and [`ExtensionPlugin`] connect custom
//!   block/inline renderers, typed commands, queries, and middleware. Built-in plugins include
//!   [`EmojiExtension`], [`MermaidExtension`], and [`EquationExtension`].

// Ensure `gpui-rich`'s `gpui-fast` feature stays synchronized with `gpui-kit`'s resolved backend.
const _: () = assert!(
    cfg!(feature = "gpui-fast") == gpui_kit::GPUI_FAST,
    "gpui-kit has the `gpui-fast` feature enabled, so `gpui-rich/gpui-fast` must also be enabled"
);

pub mod asset;
pub mod completion;
pub mod element;
pub mod emoji;
pub mod equation;
pub mod extension;
pub mod mermaid;
pub mod overlay;
pub mod shaper;
pub mod theme;
pub mod view;

pub use asset::{
    AssetProvider, FileAssetProvider, ImageAssetData, ImageAssetError, LoadedAsset,
    MemoryAssetProvider, decode_image_asset, infer_image_format,
};
pub use completion::{
    CompletionAccept, CompletionAcceptContext, CompletionAcceptKeys, CompletionBlockScope,
    CompletionDetail, CompletionItem, CompletionMenuConfig, CompletionMenuRenderer,
    CompletionMenuSnapshot, CompletionProvider, CompletionProviderId, CompletionQueryContext,
    CompletionQueryResult, CompletionSessionId, CompletionTrigger, CompletionTriggerKind,
    PrefixBoundary, ResolvedCompletionItem, fuzzy_match_completion_item, fuzzy_match_label,
    inline_preview_suffix,
};
pub use element::RichDocumentElement;
pub use emoji::{
    EMOJI_PICKER_OVERLAY_ID, EmojiCategory, EmojiConfig, EmojiEntry, EmojiExtension,
    EmojiPickerRenderer, EmojiPickerSnapshot, OpenEmojiPicker, default_emoji_catalog,
};
pub use equation::{
    EquationConfig, EquationExtension, EquationTheme, INLINE_EQUATION_EDITOR_OVERLAY_ID,
};
pub use extension::{
    BlockRenderContext, BlockRenderer, CommandExecutionResult, CustomRenderOutput,
    DirectPaintCallback, EditCommandContext, ExtensionDiagnostic, ExtensionDiagnosticKind,
    ExtensionNamespace, ExtensionNodeTarget, ExtensionPlugin, ExtensionRegistrationError,
    ExtensionRegistry, InlineMeasureContext, InlineRenderContext, InlineRenderer, QueryContext,
    ReadCommandContext, ReadCommandOutcome,
};
pub use mermaid::{MermaidConfig, MermaidExtension, MermaidTheme};
pub use overlay::{
    COMPLETION_MENU_OVERLAY_ID, OverlayAlign, OverlayAnchor, OverlayDismissPolicy, OverlayId,
    OverlayKeyAction, OverlayKeyHandler, OverlayKeyResult, OverlayOffscreenBehavior,
    OverlayPlacement, OverlayRenderContext, OverlayRenderFn, OverlaySide, OverlaySpec,
    OverlayZLayer, SMART_CHIP_POPOVER_OVERLAY_ID, is_anchor_visible_in_viewport,
    resolve_overlay_origin,
};
pub use shaper::{
    FontResolver, GpuiGlyphBackend, GpuiShaper, clear_font_resolution_cache, resolve_font_family,
    rgba_to_hsla, to_gpui_font,
};
pub use theme::{
    BlockTheme, CanvasTheme, DebugTheme, PaperTheme, RichTheme, ScrollbarTheme,
    ScrollbarVisibility, SmartChipColors, SmartChipPalette, UiTheme,
};
pub use view::{
    ActiveSearchState, ActiveSmartChipPopover, ActiveTableContext, AlignCenter, AlignJustify,
    AlignLeft, AlignRight, Backspace, BackspaceWord, CaretBounds, ClearFormatting, ClearSelection,
    CommandAllowed, Copy, Cut, DecorationProviderId, DecreaseFontSize, Delete, DeleteTableColumn,
    DeleteTableRow, DeleteWord, DropdownMenuRenderer, DropdownMenuSnapshot, Enter,
    ExtensionDiagnostics, ExtensionRequest, ImageResizeCorner, ImePreedit, IncreaseFontSize,
    Indent, InsertTableColumnAfter, InsertTableColumnBefore, InsertTableRowAbove,
    InsertTableRowBelow, MergeTableCells, MiddlewareId, MoveDocEnd, MoveDocStart, MoveDown,
    MoveLeft, MoveLineEnd, MoveLineStart, MoveRight, MoveUp, MoveWordLeft, MoveWordRight, Outdent,
    PageDown, PageUp, Paste, PastePlainText, RICH_DOCUMENT_KEY_CONTEXT, Redo, RichDocumentEvent,
    RichDocumentView, RichEditor, SelectAll, SelectDocEnd, SelectDocStart, SelectDown, SelectLeft,
    SelectLineEnd, SelectLineStart, SelectRight, SelectUp, SelectWordLeft, SelectWordRight,
    SelectedInlineImage, SelectionBounds, SelectionRects, SetHeading1, SetHeading2, SetHeading3,
    SetParagraph, SmartChipPopoverContext, SmartChipPopoverRenderer, SoftBreak, SplitTableCell,
    ThemeCustomizer, ToggleBold, ToggleBulletList, ToggleChecklist, ToggleDebugOverlay,
    ToggleInlineCode, ToggleItalic, ToggleStrikethrough, ToggleSubscript, ToggleSuperscript,
    ToggleUnderline, ToolbarSnapshot, ToolbarState, TriggerCompletion, Undo, ViewQuery,
    ViewSnapshot, ViewState, ViewportBounds, ZoomIn, ZoomOut, ZoomReset,
    register_default_keybindings,
};
pub use view::{
    BlockBounds, CanvasDragSource, CurrentHoverTarget, HitTarget, HitTargetKind, HitTestPoint,
    HoverTarget, TableBoundaryKind, TableGeometry, TableViewportGeometry,
};
pub use view::{ConfigChange, ConfigOutcome, ThemeSource, ViewConfig, ViewConfigPatch};
pub use view::{InputRule, InputRuleContext, InputRuleFeature, InputRuleMatch};
