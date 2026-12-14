//! Custom GPUI [`Element`] implementing virtualized non-paginated 6-layer rich text painting.

use crate::gpui::asset::LoadedAsset;
use crate::gpui::extension::{
    BlockCallbackResult, CustomRenderOutput, DirectPaintCallback, ErasedBlockRenderContext,
    ErasedBlockRenderer, ErasedInlineRenderContext, ErasedInlineRenderer, ExtensionDiagnostic,
    ExtensionNodeTarget, ExtensionRegistry, InlineCallbackResult,
};
use crate::gpui::overlay::{
    OverlayAnchor, OverlayId, OverlayOffscreenBehavior, OverlayPlacement, OverlayRenderContext,
    OverlayRenderFn, OverlayZLayer, is_anchor_visible_in_viewport, is_pointer_in_hover_bridge,
    resolve_overlay_origin,
};
use crate::gpui::shaper::{GpuiGlyphBackend, GpuiShaper, rgba_to_hsla};
use crate::gpui::theme::RichTheme;
use crate::gpui::view::{
    ActiveSmartChipPopover, DropdownMenuRenderer, ImageResizeCorner, ImePreedit, RichDocumentView,
    SmartChipPopoverContext, SmartChipPopoverRenderer, image_resize_handle_rects,
};
use crate::layout::block::{BlockLayout, BlockLayoutKind, TableCellLayout, TableLayout};
use crate::layout::flow::{HorizontalMetrics, VisibleBlock, resolve_horizontal_metrics};
use crate::layout::geometry::{Insets, Rect, pt_to_px};
use crate::layout::line::{InlineBoxFragment, LineFragment, ParagraphLayout, TextFragment};
use crate::model::block::{BlockId, BlockShapeKind};
use crate::model::decoration::{
    DecorationContext, DecorationWriter, InlineDecoration, OverlayDecorationKind,
};
use crate::model::inline::{ChipKind, ImageAssetId, InlineObject, InlineObjectId};
use crate::model::payload::CustomPayload;
use crate::model::selection::{Affinity, DocumentSelection};
use crate::model::style::{RgbaColor, SharedStr, UnderlineKind};
use gpui_kit::{
    AnyElement, App, AvailableSpace, BorderStyle, Bounds, ClipboardItem, ContentMask, Corners,
    CursorStyle, Edges, Element, ElementId, ElementInputHandler, Entity, FocusHandle,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, InteractiveElement,
    IntoElement, LayoutId, Length, MouseButton, MouseMoveEvent, ParentElement, Pixels, Point,
    SharedString, StrikethroughStyle, Style, Styled, TextRun, UnderlineStyle, Window, div, fill,
    outline, point, px, quad, size,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Weak};

mod accessibility;
mod canvas_layers;
mod decorations;
mod hosted_elements;
mod paint;
mod prepaint;

use paint::{
    build_smart_chip_popover_element, collect_pending_custom_nodes, paint_block_chrome,
    paint_block_foreground, paint_block_inline_backgrounds, paint_decoration_overlay,
    paint_ime_preedit, paint_selected_image_handles, paint_small_label, shape_small_label,
};

const OVERSCAN_PX: f32 = 300.0;

type GpuiTableLayout = TableLayout<GpuiGlyphBackend>;
pub(super) type TablePaintCache = HashMap<BlockId, TablePaintIndex>;

#[derive(Default)]
struct TablePaintCells(HashMap<BlockId, Vec<usize>>);

impl TablePaintCells {
    fn iter<'a>(
        &'a self,
        id: BlockId,
        table: &'a GpuiTableLayout,
    ) -> impl Iterator<Item = &'a TableCellLayout<GpuiGlyphBackend>> {
        self.0
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&index| &table.cells[index])
    }
}

pub(super) struct TablePaintIndex {
    layout: Weak<BlockLayout<GpuiGlyphBackend>>,
    leaves: usize,
    bounds: Vec<(f32, f32)>,
}

impl TablePaintIndex {
    fn new(layout: &Arc<BlockLayout<GpuiGlyphBackend>>, table: &GpuiTableLayout) -> Self {
        let leaves = table.cells.len().next_power_of_two();
        let mut bounds = vec![(f32::INFINITY, f32::NEG_INFINITY); 2 * leaves];
        for (bounds, cell) in bounds[leaves..].iter_mut().zip(&table.cells) {
            *bounds = if cell.rect.y.is_finite()
                && cell.rect.bottom().is_finite()
                && cell
                    .children
                    .iter()
                    .all(|child| block_paint_fits_cell(&child.layout, child.y, cell.rect.height))
            {
                (cell.rect.y, cell.rect.bottom())
            } else {
                (f32::NEG_INFINITY, f32::INFINITY)
            };
        }
        // Subtree bounds prune offscreen cells even when a long rowspan crosses many rows.
        for node in (1..leaves).rev() {
            let (left_top, left_bottom) = bounds[2 * node];
            let (right_top, right_bottom) = bounds[2 * node + 1];
            bounds[node] = (left_top.min(right_top), left_bottom.max(right_bottom));
        }
        Self {
            layout: Arc::downgrade(layout),
            leaves,
            bounds,
        }
    }

    fn collect(&self, node: usize, min_y: f32, max_y: f32, cells: &mut Vec<usize>) {
        let (top, bottom) = self.bounds[node];
        if top > bottom || top > max_y || bottom < min_y {
            return;
        }
        if node >= self.leaves {
            cells.push(node - self.leaves);
        } else {
            self.collect(2 * node, min_y, max_y, cells);
            self.collect(2 * node + 1, min_y, max_y, cells);
        }
    }
}

fn block_paint_fits_cell(
    layout: &BlockLayout<GpuiGlyphBackend>,
    top: f32,
    cell_height: f32,
) -> bool {
    if !(top >= 0.0 && top + layout.height <= cell_height + 0.01) {
        return false;
    }
    let paragraph = match &layout.kind {
        BlockLayoutKind::Paragraph(paragraph)
        | BlockLayoutKind::Heading { paragraph, .. }
        | BlockLayoutKind::ListItem { paragraph, .. }
        | BlockLayoutKind::CodeBlock { paragraph, .. } => paragraph,
        BlockLayoutKind::Blockquote { children, .. }
        | BlockLayoutKind::FootnoteBody { children, .. } => {
            return children
                .iter()
                .all(|child| block_paint_fits_cell(&child.layout, top + child.y, cell_height));
        }
        BlockLayoutKind::HorizontalRule { .. } => return true,
        // A hosted renderer or nested table can paint outside its measured block.
        _ => return false,
    };
    let content_y = top + layout.content_origin().y;
    paragraph.lines.iter().all(|line| {
        line.fragments.iter().all(|fragment| match fragment {
            LineFragment::Text(text) => {
                let baseline = content_y + line.baseline_y - text.baseline_shift_px;
                let extent = (2.0 * text.font_size_px).max(text.ascent.max(text.descent));
                baseline - extent >= -OVERSCAN_PX && baseline + extent <= cell_height + OVERSCAN_PX
            }
            LineFragment::InlineBox(inline) => {
                let rect = line.inline_box_rect(inline);
                !matches!(&inline.object, InlineObject::Custom { .. })
                    && content_y + rect.y >= 0.0
                    && content_y + rect.bottom() <= cell_height + 0.01
            }
            LineFragment::Tab(_) => true,
        })
    })
}

struct TablePaintViewport<'a> {
    cache: &'a mut TablePaintCache,
    cells: TablePaintCells,
    min_y: f32,
    max_y: f32,
    zoom: f32,
}

impl TablePaintViewport<'_> {
    fn prepare(
        &mut self,
        layout: &Arc<BlockLayout<GpuiGlyphBackend>>,
        table: &GpuiTableLayout,
        origin_y: f32,
    ) -> Vec<usize> {
        let index = self
            .cache
            .entry(layout.id)
            .or_insert_with(|| TablePaintIndex::new(layout, table));
        if !std::ptr::eq(index.layout.as_ptr(), Arc::as_ptr(layout)) {
            *index = TablePaintIndex::new(layout, table);
        }
        let border = pt_to_px(table.border_style.width_pt, self.zoom).max(1.0);
        let mut cells = Vec::new();
        index.collect(
            1,
            self.min_y - origin_y - border,
            self.max_y - origin_y + border,
            &mut cells,
        );
        cells
    }

    fn finish(self) -> TablePaintCells {
        self.cache.retain(|id, _| self.cells.0.contains_key(id));
        self.cells
    }
}
fn visit_visible_decoration_blocks(
    layout: &BlockLayout<GpuiGlyphBackend>,
    x: f32,
    y: f32,
    top_level_index: Option<usize>,
    vertical: std::ops::Range<f32>,
    table_cells: &TablePaintCells,
    visit: &mut impl FnMut(&BlockLayout<GpuiGlyphBackend>, f32, f32, Option<usize>),
) {
    if y + layout.height < vertical.start || y > vertical.end {
        return;
    }
    visit(layout, x, y, top_level_index);
    if let Some(children) = layout.children() {
        for child in children {
            visit_visible_decoration_blocks(
                &child.layout,
                x + child.x,
                y + child.y,
                None,
                vertical.clone(),
                table_cells,
                visit,
            );
        }
    } else if let Some(table) = layout.table_layout() {
        let content = layout.content_origin();
        for cell in table_cells.iter(layout.id, table) {
            for child in &cell.children {
                visit_visible_decoration_blocks(
                    &child.layout,
                    x + content.x + cell.rect.x + child.x,
                    y + content.y + cell.rect.y + child.y,
                    None,
                    vertical.clone(),
                    table_cells,
                    visit,
                );
            }
        }
    }
}

/// Custom GPUI element painting the continuous non-paginated document canvas.
pub struct RichDocumentElement {
    view: Entity<RichDocumentView>,
}

impl RichDocumentElement {
    /// Creates a document canvas element bound to `view`.
    pub fn new(view: Entity<RichDocumentView>) -> Self {
        Self { view }
    }
}

// `gpui-fast` supplies a blanket `impl<T: Element> IntoElement for T`, while upstream `gpui-pre` requires an explicit impl.
#[cfg(not(feature = "gpui-fast"))]
impl IntoElement for RichDocumentElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// Prepaint payload for painting an empty-document placeholder prompt on Layer 4.
struct PrepaintPlaceholder {
    text: SharedString,
    x: f32,
    y: f32,
    font_size_px: f32,
}

struct PrepaintBlockDecoration {
    block_id: BlockId,
    rect: Rect,
    highlight: Option<RgbaColor>,
    outline: Option<RgbaColor>,
    placeholder: Option<PrepaintPlaceholder>,
    gutter: Option<(Rect, String)>,
}

/// Prepaint payload for painting an ephemeral IME preedit composition overlay on Layer 5.
struct PrepaintPreedit {
    preedit: ImePreedit,
    anchor_rect: Rect,
    font_size_px: f32,
}

/// Resolved Layer 5 overlay from a [`crate::model::decoration::DecorationProvider`].
enum PrepaintDecorationOverlay {
    GhostText {
        anchor_rect: Rect,
        font_size_px: f32,
        text: String,
        color: Option<RgbaColor>,
    },
    RemoteCaret {
        caret_rect: Rect,
        color: RgbaColor,
        label: Option<String>,
    },
}

struct PendingCustomBlock {
    block_id: BlockId,
    shape: BlockShapeKind,
    kind: SharedStr,
    data: CustomPayload,
    canvas_rect: Rect,
    chrome: Insets,
    is_chrome: bool,
    renderer: Rc<dyn ErasedBlockRenderer>,
}

struct PendingCustomInline {
    block_id: BlockId,
    object_id: InlineObjectId,
    kind: SharedStr,
    data: CustomPayload,
    canvas_rect: Rect,
    font_size_pt: f32,
    text_color: RgbaColor,
    renderer: Rc<dyn ErasedInlineRenderer>,
}

enum PrepaintedCustomChrome {
    Element(Bounds<Pixels>, AnyElement),
    DirectPaint(Bounds<Pixels>, DirectPaintCallback),
}

struct SelectedImageOverlay {
    canvas_rect: Rect,
    preview_rect: Option<Rect>,
    preview_label: Option<String>,
}

struct ColumnDividerGuide {
    canvas_x: f32,
    table_y: f32,
    table_height: f32,
    dragging: bool,
}

fn table_row_rect(
    table: &GpuiTableLayout,
    origin: crate::layout::geometry::Point,
    row: usize,
) -> Option<Rect> {
    let height = *table.row_heights.get(row)?;
    let y = table.row_heights.iter().take(row).sum::<f32>();
    Some(Rect::new(origin.x, origin.y + y, table.total_width, height))
}

fn table_column_rect(
    table: &GpuiTableLayout,
    origin: crate::layout::geometry::Point,
    col: usize,
) -> Option<Rect> {
    let width = *table.column_widths.get(col)?;
    let x = table.column_widths.iter().take(col).sum::<f32>();
    Some(Rect::new(origin.x + x, origin.y, width, table.total_height))
}

fn table_cell_rect(
    table: &GpuiTableLayout,
    origin: crate::layout::geometry::Point,
    row: usize,
    col: usize,
) -> Option<Rect> {
    let cell = table.cells.iter().find(|cell| {
        cell.row <= row
            && row < cell.row + usize::from(cell.rowspan)
            && cell.col <= col
            && col < cell.col + usize::from(cell.colspan)
    })?;
    Some(cell.rect.translate(origin.x, origin.y))
}

struct PendingAnchoredOverlay {
    id: OverlayId,
    z_layer: OverlayZLayer,
    anchor_rect: Rect,
    full_viewport: bool,
    placement: OverlayPlacement,
    hover_bridge: bool,
    render: OverlayRenderFn,
}

#[derive(Clone)]
struct BlockChromeControls {
    heading_chevrons: bool,
    heading_collapse_overrides: Arc<HashMap<BlockId, bool>>,
    code_copy: bool,
    code_delete: bool,
    code_language: bool,
    hovered_code_block: Option<BlockId>,
    hovered_code_copy: Option<BlockId>,
    hovered_code_delete: Option<BlockId>,
    hovered_code_language: Option<BlockId>,
    active_code_language: Option<BlockId>,
    pinned_block: Option<BlockId>,
    copied_code_block: Option<BlockId>,
}

impl BlockChromeControls {
    fn nested(&self) -> Self {
        Self {
            heading_chevrons: false,
            code_delete: false,
            ..self.clone()
        }
    }
}

/// Prepaint payload passed from `Element::prepaint` into `Element::paint`.
pub struct RichPrepaintState {
    visible_blocks: Vec<VisibleBlock<GpuiGlyphBackend>>,
    table_paint_cells: TablePaintCells,
    accessibility_nodes: Vec<accessibility::SemanticNode>,
    selection_rects: Vec<Rect>,
    search_match_highlights: Vec<(Rect, bool)>,
    decoration_highlights: Vec<(Rect, RgbaColor)>,
    block_decorations: Vec<PrepaintBlockDecoration>,
    block_inline_decorations: HashMap<BlockId, Vec<InlineDecoration>>,
    decoration_overlays: Vec<PrepaintDecorationOverlay>,
    image_assets: HashMap<ImageAssetId, LoadedAsset>,
    selected_image_overlay: Option<SelectedImageOverlay>,
    column_divider_guide: Option<ColumnDividerGuide>,
    reorder_guide: Option<Rect>,
    file_drop_caret: Option<Rect>,
    handled_custom_blocks: HashSet<BlockId>,
    handled_custom_inlines: HashSet<(BlockId, InlineObjectId)>,
    chrome_custom_nodes: HashMap<BlockId, PrepaintedCustomChrome>,
    hosted_custom_elements: Vec<(Bounds<Pixels>, AnyElement)>,
    direct_custom_paints: Vec<(Bounds<Pixels>, DirectPaintCallback)>,
    placeholder: Option<PrepaintPlaceholder>,
    caret_rect: Option<Rect>,
    preedit_overlay: Option<PrepaintPreedit>,
    scroll_x: f32,
    scroll_y: f32,
    total_height: f32,
    horizontal: HorizontalMetrics,
    zoom: f32,
    debug_overlay: bool,
    chrome_controls: BlockChromeControls,
    hover_bridges: Vec<(OverlayId, Rect, Rect)>,
    editable: bool,
    focused: bool,
    focus_handle: FocusHandle,
    theme: RichTheme,
    cursor_style: CursorStyle,
    hitbox: Hitbox,
}

impl Element for RichDocumentElement {
    type RequestLayoutState = ();
    type PrepaintState = RichPrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("rich-document-canvas".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<gpui_kit::Role> {
        Some(gpui_kit::Role::Document)
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut gpui_kit::A11ySubtreeBuilder<'_>,
    ) {
        accessibility::project_visible_nodes(
            builder,
            std::mem::take(&mut prepaint.accessibility_nodes),
        );
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = Length::Definite(gpui_kit::relative(1.0));
        style.size.height = Length::Definite(gpui_kit::relative(1.0));
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.prepaint_canvas(bounds, window, cx)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_canvas(bounds, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests;
