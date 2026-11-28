//! GPUI rendering and interaction layer for non-paginated `gpui-rich` documents.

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
