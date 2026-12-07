//! Interactive GPUI view hosting [`RichDocumentElement`] with command-driven actions,
//! policy gating, theming, host events, keyboard navigation, IME input, and core editing.

use crate::gpui::asset::{AssetProvider, LoadedAsset, decode_bundled_image, decode_image_asset};
use crate::gpui::completion::{CompletionManager, CompletionMenuConfig, CompletionMenuRenderer};
use crate::gpui::element::{RichDocumentElement, TablePaintCache};
use crate::gpui::extension::{
    BlockRenderer, CommandExecutionResult, EditCommandContext, ExtensionDiagnostic,
    ExtensionPlugin, ExtensionRegistrationError, ExtensionRegistry, InlineRenderer, QueryContext,
    ReadCommandContext, ReadCommandOutcome,
};
use crate::gpui::overlay::{
    OverlayId, OverlayKeyAction, OverlayKeyResult, OverlayRegistry, OverlaySpec,
};
use crate::gpui::shaper::{FontResolver, GpuiGlyphBackend, GpuiShaper};
use crate::gpui::theme::{RichTheme, ScrollbarVisibility};
use crate::layout::block::BlockChromeMetrics;
use crate::layout::flow::{FlowLayout, TableColumnDividerHit, resolve_horizontal_metrics};
use crate::layout::geometry::{Point, Rect, pt_to_px};
use crate::layout::shaper::ShaperRunSpec;
use crate::model::block::{
    BlockId, BlockKind, BlockNode, BlockSpec, ColumnSpec, Document, ListKind, NumberStyle,
};
use crate::model::clipboard::{ClipboardBlock, ClipboardFragment};
use crate::model::codec::{CodecError, DynamicDocumentCodec};
use crate::model::command::{
    CommandDecision, CommandEffectKind, CommandMiddleware, CommandOutcome, CommandResolution,
    CommandSource, Edit, ExtensionCommand, ExtensionInvocation, InteractionPolicy, MarkKind,
    MiddlewareContext, MoveDirection, MoveUnit, ReadOnly, ResolvedCommand, RichCommand,
};
use crate::model::decoration::DecorationProvider;
use crate::model::inline::{
    ChipKind, ImageAssetId, ImageAssetSource, InlineContent, InlineObject, InlineObjectId,
    InlineSpec, OBJECT_REPLACEMENT_UTF8_LEN,
};
use crate::model::selection::{Affinity, DocPos, DocumentSelection, PathSegment};
use crate::model::style::{
    BlockStyle, Edges, HorizontalLayout, InlineStyle, LinkTarget, NamedStyle, RgbaColor, StyleId,
    StyleSheet, TextAlign,
};
use crate::model::sync::{CrdtSyncBridge, SyncDelta};
use crate::model::transaction::{
    BoundaryDeleteOutcome, ChangeSet, History, HistoryMergeGroup, Step, Transaction,
};
use gpui_kit::base::{Scrollbar, ScrollbarAxis, ScrollbarHandle, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, ClipboardItem, Context, Element, ElementId, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point as GpuiPoint,
    Refineable, Render, ScrollDelta, ScrollEvent, Size as GpuiSize, StyleRefinement, Styled, Task,
    UTF16Selection, Window, actions, div, point, px, size,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

mod actions;
mod anchors;
mod canvas_drag;
mod clipboard;
mod code_language_picker;
mod commands;
pub(crate) mod components;
mod hover_popup;
mod input;
mod navigation;
pub(crate) use navigation::reveal_scroll_for_rect;
mod queries;
mod selection_toolbar;
pub use selection_toolbar::{SelectionLinkHandler, SelectionToolbarConfig};
mod source;
mod structure;
mod table;

pub use crate::model::query::ActiveTableContext;
pub use actions::*;
pub use canvas_drag::CanvasDragSource;
pub use code_language_picker::{CodeBlockLanguagePickerRenderer, CodeBlockLanguagePickerSnapshot};
pub use components::{DropdownMenuRenderer, DropdownMenuSnapshot};
pub use hover_popup::{
    HoverPopupConfig, HoverPopupContext, HoverPopupRenderer, HoverPopupTarget, ImageEditHandler,
    ImageEditRequest, LinkEditHandler, LinkEditRequest,
};
pub(crate) use input::image_resize_handle_rects;
use input::{
    extract_clipboard_fragment, extract_clipboard_html, is_external_uri, last_text_pos_in_nodes,
    next_grapheme_boundary, next_word_boundary, previous_grapheme_boundary, previous_word_boundary,
    table_cell_of,
};
pub use queries::*;
pub(crate) use structure::is_escaped;
pub use structure::{InputRule, InputRuleContext, InputRuleFeature, InputRuleMatch};

const CARET_BLINK_PAUSE_DELAY: Duration = Duration::from_millis(500);
const CARET_SCROLL_MARGIN_PX: f32 = 28.0;
const MAX_LIST_INDENT_LEVEL: u8 = 6;
const CLIPBOARD_HTML_METADATA_KEY: &str = "gpui_rich_html";
const CLIPBOARD_FRAGMENT_METADATA_KEY: &str = "gpui_rich_fragment_v1";

/// Theme resolution policy used when a view is initialized or configured.
#[derive(Clone)]
#[non_exhaustive]
pub enum ThemeSource {
    Explicit(Box<RichTheme>),
    FollowApp,
}

/// Controls when clicking a hyperlink activates it in an editable view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LinkActivation {
    /// Plain click activates links in read-only views; `Cmd`/`Ctrl`+click activates them in editable views.
    #[default]
    ModifierInEditor,
    /// Plain click activates links even in editable views.
    SingleClick,
}

/// Initial host-facing configuration for a rich document view.
#[derive(Clone)]
#[non_exhaustive]
pub struct ViewConfig {
    pub policy: InteractionPolicy,
    pub theme: ThemeSource,
    pub style_override: Option<StyleSheet>,
    pub chrome_metrics: BlockChromeMetrics,
    pub completion: CompletionMenuConfig,
    pub completion_renderer: Option<CompletionMenuRenderer>,
    pub hover_popup: HoverPopupConfig,
    pub hover_popup_renderer: Option<HoverPopupRenderer>,
    pub emit_hover_events: bool,
    pub open_external_links: bool,
    pub link_activation: LinkActivation,
}

impl Default for ViewConfig {
    fn default() -> Self {
        Self {
            policy: InteractionPolicy::viewer(),
            theme: ThemeSource::Explicit(Box::default()),
            style_override: None,
            chrome_metrics: BlockChromeMetrics::default(),
            completion: CompletionMenuConfig::default(),
            completion_renderer: None,
            hover_popup: HoverPopupConfig::default(),
            hover_popup_renderer: None,
            emit_hover_events: false,
            open_external_links: true,
            link_activation: LinkActivation::default(),
        }
    }
}

impl ViewConfig {
    /// Sets the interaction policy governing user commands.
    pub fn with_policy(mut self, policy: InteractionPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Sets the theme resolution source.
    pub fn with_theme(mut self, theme: ThemeSource) -> Self {
        self.theme = theme;
        self
    }

    /// Sets a view-only stylesheet overlay merged during layout.
    pub fn with_style_override(mut self, style_override: Option<StyleSheet>) -> Self {
        self.style_override = style_override;
        self
    }

    /// Sets view-only block chrome geometry metrics.
    pub fn with_chrome_metrics(mut self, chrome_metrics: BlockChromeMetrics) -> Self {
        self.chrome_metrics = chrome_metrics;
        self
    }

    /// Sets completion menu sizing configuration.
    pub fn with_completion(mut self, completion: CompletionMenuConfig) -> Self {
        self.completion = completion;
        self
    }

    /// Sets an optional custom completion menu renderer.
    pub fn with_completion_renderer(
        mut self,
        completion_renderer: Option<CompletionMenuRenderer>,
    ) -> Self {
        self.completion_renderer = completion_renderer;
        self
    }

    /// Sets built-in hover popup configuration.
    pub fn with_hover_popup(mut self, hover_popup: HoverPopupConfig) -> Self {
        self.hover_popup = hover_popup;
        self
    }

    /// Sets an optional custom hover popup renderer.
    pub fn with_hover_popup_renderer(
        mut self,
        hover_popup_renderer: Option<HoverPopupRenderer>,
    ) -> Self {
        self.hover_popup_renderer = hover_popup_renderer;
        self
    }

    /// Enables or disables structured pointer hover events.
    pub fn with_emit_hover_events(mut self, emit_hover_events: bool) -> Self {
        self.emit_hover_events = emit_hover_events;
        self
    }

    /// Controls whether external links open automatically on click.
    pub fn with_open_external_links(mut self, open_external_links: bool) -> Self {
        self.open_external_links = open_external_links;
        self
    }

    /// Controls whether links activate on plain click or require a modifier in editable views.
    pub fn with_link_activation(mut self, link_activation: LinkActivation) -> Self {
        self.link_activation = link_activation;
        self
    }
}

/// A field operation in a [`ViewConfigPatch`].
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ConfigChange<T> {
    #[default]
    Keep,
    Set(T),
    Clear,
}

impl<T> ConfigChange<T> {
    fn resolve(self, default: impl FnOnce() -> T) -> Option<T> {
        match self {
            Self::Keep => None,
            Self::Set(value) => Some(value),
            Self::Clear => Some(default()),
        }
    }

    fn optional(self) -> Option<Option<T>> {
        match self {
            Self::Keep => None,
            Self::Set(value) => Some(Some(value)),
            Self::Clear => Some(None),
        }
    }
}

/// Partial update to host-facing view configuration. `Clear` restores that setting's default.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct ViewConfigPatch {
    pub policy: ConfigChange<InteractionPolicy>,
    pub theme: ConfigChange<ThemeSource>,
    pub style_override: ConfigChange<StyleSheet>,
    pub chrome_metrics: ConfigChange<BlockChromeMetrics>,
    pub completion: ConfigChange<CompletionMenuConfig>,
    pub completion_renderer: ConfigChange<CompletionMenuRenderer>,
    pub hover_popup: ConfigChange<HoverPopupConfig>,
    pub hover_popup_renderer: ConfigChange<HoverPopupRenderer>,
    pub emit_hover_events: ConfigChange<bool>,
    pub open_external_links: ConfigChange<bool>,
    pub link_activation: ConfigChange<LinkActivation>,
}

impl ViewConfigPatch {
    /// Creates an empty configuration patch that leaves all settings unchanged.
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates the interaction policy.
    pub fn with_policy(mut self, change: ConfigChange<InteractionPolicy>) -> Self {
        self.policy = change;
        self
    }

    /// Updates the theme resolution source.
    pub fn with_theme(mut self, change: ConfigChange<ThemeSource>) -> Self {
        self.theme = change;
        self
    }

    /// Updates the view-only stylesheet overlay.
    pub fn with_style_override(mut self, change: ConfigChange<StyleSheet>) -> Self {
        self.style_override = change;
        self
    }

    /// Updates block chrome metrics.
    pub fn with_chrome_metrics(mut self, change: ConfigChange<BlockChromeMetrics>) -> Self {
        self.chrome_metrics = change;
        self
    }

    /// Updates completion menu sizing.
    pub fn with_completion(mut self, change: ConfigChange<CompletionMenuConfig>) -> Self {
        self.completion = change;
        self
    }

    /// Updates the custom completion menu renderer.
    pub fn with_completion_renderer(
        mut self,
        change: ConfigChange<CompletionMenuRenderer>,
    ) -> Self {
        self.completion_renderer = change;
        self
    }

    /// Updates built-in hover popup configuration.
    pub fn with_hover_popup(mut self, change: ConfigChange<HoverPopupConfig>) -> Self {
        self.hover_popup = change;
        self
    }

    /// Updates the custom hover popup renderer.
    pub fn with_hover_popup_renderer(mut self, change: ConfigChange<HoverPopupRenderer>) -> Self {
        self.hover_popup_renderer = change;
        self
    }

    /// Updates whether hover events are emitted.
    pub fn with_emit_hover_events(mut self, change: ConfigChange<bool>) -> Self {
        self.emit_hover_events = change;
        self
    }

    /// Updates whether external links open automatically.
    pub fn with_open_external_links(mut self, change: ConfigChange<bool>) -> Self {
        self.open_external_links = change;
        self
    }

    /// Updates how clicks activate hyperlinks in editable views.
    pub fn with_link_activation(mut self, change: ConfigChange<LinkActivation>) -> Self {
        self.link_activation = change;
        self
    }
}

/// Result of applying a configuration patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConfigOutcome {
    Unchanged,
    Changed,
}

/// Optional host callback applied on top of the resolved [`RichTheme`] (including live
/// `gpui-kit` theme updates when [`ThemeSource::FollowApp`] is configured).
pub type ThemeCustomizer = Rc<dyn Fn(&mut RichTheme, &App)>;

/// Context passed to a custom [`SmartChipPopoverRenderer`].
pub struct SmartChipPopoverContext<'render> {
    pub(crate) popover: &'render ActiveSmartChipPopover,
    pub(crate) view: Entity<RichDocumentView>,
    pub(crate) theme: &'render RichTheme,
    pub(crate) zoom: f32,
}

impl<'render> SmartChipPopoverContext<'render> {
    /// Borrows the active smart-chip popover metadata.
    pub const fn popover(&self) -> &'render ActiveSmartChipPopover {
        self.popover
    }

    /// Borrows the owning [`RichDocumentView`] entity handle.
    pub const fn view(&self) -> &Entity<RichDocumentView> {
        &self.view
    }

    /// Borrows the active [`RichTheme`].
    pub const fn theme(&self) -> &'render RichTheme {
        self.theme
    }

    /// Returns the current document zoom factor.
    pub const fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Copies the chip label to the system clipboard and dismisses the popover.
    pub fn copy_label_and_dismiss(&self, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.popover.label.clone()));
        self.dismiss(cx);
    }

    /// Dismisses the active smart chip popover.
    pub fn dismiss(&self, cx: &mut App) {
        self.view.update(cx, |this, cx| {
            this.dismiss_chip_popover(cx);
        });
    }
}

/// Optional host callback replacing the default smart chip popover UI.
pub type SmartChipPopoverRenderer =
    Rc<dyn Fn(&SmartChipPopoverContext<'_>, &mut Window, &mut App) -> AnyElement>;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RichScrollMetrics {
    pub viewport_bounds: Bounds<Pixels>,
    pub content_size: GpuiSize<Pixels>,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub pending_scroll: Option<(f32, f32)>,
}

#[derive(Clone, Default)]
pub(crate) struct RichScrollbarHandle(Rc<Cell<RichScrollMetrics>>);

impl RichScrollbarHandle {
    fn sync_from_view(
        &self,
        viewport_bounds: Bounds<Pixels>,
        canvas_width: f32,
        total_height: f32,
        scroll_x: f32,
        scroll_y: f32,
    ) {
        let viewport_width = f32::from(viewport_bounds.size.width).max(0.0);
        let viewport_height = f32::from(viewport_bounds.size.height).max(0.0);
        // Avoid showing a scrollbar for sub-pixel layout rounding when content fits.
        let content_width = if canvas_width > viewport_width + 1.0 {
            canvas_width
        } else {
            viewport_width
        };
        let content_height = if total_height > viewport_height + 1.0 {
            total_height
        } else {
            viewport_height
        };
        let mut metrics = self.0.get();
        metrics.viewport_bounds = viewport_bounds;
        metrics.content_size = size(px(content_width), px(content_height));
        if metrics.pending_scroll.is_none() {
            metrics.scroll_x = scroll_x;
            metrics.scroll_y = scroll_y;
        }
        self.0.set(metrics);
    }

    fn take_pending_scroll(&self) -> Option<(f32, f32)> {
        let mut metrics = self.0.get();
        let pending = metrics.pending_scroll.take()?;
        self.0.set(metrics);
        Some(pending)
    }
}

impl ScrollbarHandle for RichScrollbarHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.get().viewport_bounds
    }

    fn offset(&self) -> GpuiPoint<Pixels> {
        let metrics = self.0.get();
        point(px(-metrics.scroll_x), px(-metrics.scroll_y))
    }

    fn set_offset(&self, offset: GpuiPoint<Pixels>) {
        let mut metrics = self.0.get();
        let max_x = (f32::from(metrics.content_size.width)
            - f32::from(metrics.viewport_bounds.size.width))
        .max(0.0);
        let max_y = (f32::from(metrics.content_size.height)
            - f32::from(metrics.viewport_bounds.size.height))
        .max(0.0);
        let next_x = (-f32::from(offset.x)).clamp(0.0, max_x);
        let next_y = (-f32::from(offset.y)).clamp(0.0, max_y);
        metrics.scroll_x = next_x;
        metrics.scroll_y = next_y;
        metrics.pending_scroll = Some((next_x, next_y));
        self.0.set(metrics);
    }

    fn content_size(&self) -> GpuiSize<Pixels> {
        self.0.get().content_size
    }
}

/// Interactive viewer and rich text editor host for a non-paginated document.
pub struct RichDocumentView {
    pub(crate) document: Document,
    source: Option<Box<source::SourceView>>,
    pub(crate) history: History,
    pub(crate) flow: FlowLayout<GpuiGlyphBackend>,
    pub(super) table_paint_cache: TablePaintCache,
    pub(crate) selection: Option<DocumentSelection>,
    pub focus_handle: FocusHandle,
    pub(crate) scroll_x: f32,
    pub(crate) scroll_y: f32,
    pub(crate) scrollbar_handle: RichScrollbarHandle,
    pub(crate) zoom: f32,
    pub(crate) debug_overlay: bool,
    policy: InteractionPolicy,
    theme: RichTheme,
    follow_app_theme: bool,
    theme_customizer: Option<ThemeCustomizer>,
    pub(crate) last_ui_font_family: gpui_kit::SharedString,
    pub(crate) placeholder: Option<gpui_kit::SharedString>,
    pub(crate) smart_chip_popover_renderer: Option<SmartChipPopoverRenderer>,
    pub(crate) dropdown_menu_renderer: Option<DropdownMenuRenderer>,
    pub(crate) code_block_language_picker_renderer: Option<CodeBlockLanguagePickerRenderer>,
    pub(crate) active_code_language_picker_block: Option<BlockId>,
    pub open_external_links: bool,
    pub link_activation: LinkActivation,
    pub ime_preedit: Option<ImePreedit>,
    pub(crate) extensions: ExtensionRegistry,
    pub(crate) extension_diagnostics: Vec<ExtensionDiagnostic>,
    pub(crate) navigation: navigation::NavigationState,
    pub(crate) pending_reveal: Option<DocPos>,
    input_rules: Vec<Box<dyn InputRule>>,
    pending_input_rule_undo: Option<structure::InputRuleUndo>,
    pub(crate) font_resolver: Option<Box<FontResolver>>,
    pub(crate) decoration_providers: Vec<(DecorationProviderId, RegisteredDecorationProvider)>,
    pub(crate) last_viewport_bounds: Bounds<Pixels>,
    pub(crate) hover_target: Option<HoverTarget>,
    emit_hover_events: bool,
    canvas_hover_position: Option<GpuiPoint<Pixels>>,
    last_reported_viewport: (f32, f32, f32),
    canvas_drag: Option<canvas_drag::CanvasDrag>,
    pub(crate) hovered_link: bool,
    pub(crate) hovered_code_block: Option<BlockId>,
    pub(crate) hovered_code_copy: Option<BlockId>,
    pub(crate) hovered_code_delete: Option<BlockId>,
    pub(crate) hovered_code_language: Option<BlockId>,
    canvas_drag_scroll_pending: bool,
    external_drag_position: Option<GpuiPoint<Pixels>>,
    pub(crate) hovered_pointer: bool,
    pub(crate) caret_visible: bool,
    pub(crate) last_ime_anchor: Option<Option<(i32, i32, i32, i32)>>,
    pub(crate) copied_code_block: Option<BlockId>,
    pub(crate) selected_image: Option<SelectedInlineImage>,
    pub(crate) hovered_image: Option<SelectedInlineImage>,
    pub(crate) image_resize_drag: Option<ImageResizeDrag>,
    pub(crate) hovered_image_handle: Option<ImageResizeCorner>,
    pub(crate) active_chip_popover: Option<ActiveSmartChipPopover>,
    pub(crate) overlays: OverlayRegistry,
    pub(crate) completion: CompletionManager,
    pub(crate) hover_popup: hover_popup::HoverPopupState,
    pub(crate) selection_toolbar: selection_toolbar::SelectionToolbarState,
    pub(crate) hovered_column_divider: Option<TableColumnDividerHit>,
    pub(crate) table_column_drag: Option<TableColumnDrag>,
    pub(crate) table_controls: table::TableControlsState,
    pub(crate) asset_provider: Option<Arc<dyn AssetProvider>>,
    pub(crate) asset_cache: HashMap<ImageAssetId, LoadedAsset>,
    asset_tasks: HashMap<ImageAssetId, Task<()>>,
    _copy_feedback_task: Task<()>,
    _paste_task: Task<()>,
    document_revision: u64,
    was_focused: bool,
    blink_epoch: usize,
    _blink_task: Task<()>,
    middleware: Vec<(MiddlewareId, Box<dyn CommandMiddleware>)>,
    next_middleware_id: u64,
    next_decoration_provider_id: u64,
    dragging: bool,
    drag_moved: bool,
    drag_origin: Option<Point>,
    drag_anchor_pos: Option<DocPos>,
    pending_link: Option<String>,
    pending_chip: Option<(BlockId, InlineObjectId)>,
    pending_footnote: Option<crate::model::anchors::AnchorId>,
}

impl EventEmitter<RichDocumentEvent> for RichDocumentView {}

mod configuration_and_document;
mod presentation_and_focus;
mod scrolling;
impl RichDocumentView {
    /// Creates a new interactive viewer wrapping `document` with [`InteractionPolicy::viewer`]
    /// and [`RichTheme::light`].
    pub fn new(document: Document, cx: &mut Context<Self>) -> Self {
        Self::new_with_config(document, ViewConfig::default(), cx)
    }
}

mod interactive_render;

mod editor_element;
pub use editor_element::RichEditor;
