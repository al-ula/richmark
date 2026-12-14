//! Layer 1-5 painting helpers, custom node collectors, overlays, and popovers for [`RichDocumentElement`].

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_custom_chrome_or_fallback(
    block_id: BlockId,
    bounds: Rect,
    block_x: f32,
    block_y: f32,
    zoom: f32,
    viewport_bounds: Bounds<Pixels>,
    chrome_custom_nodes: &mut HashMap<BlockId, PrepaintedCustomChrome>,
    theme: &RichTheme,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(custom_chrome) = chrome_custom_nodes.remove(&block_id) {
        match custom_chrome {
            PrepaintedCustomChrome::DirectPaint(node_bounds, paint_callback) => {
                paint_callback(node_bounds, theme, window, cx);
            }
            PrepaintedCustomChrome::Element(node_bounds, mut element) => {
                let clipped_mask = viewport_bounds.intersect(&node_bounds);
                window.with_content_mask(
                    Some(ContentMask {
                        bounds: clipped_mask,
                    }),
                    |window| {
                        element.paint(window, cx);
                    },
                );
            }
        }
    } else {
        let origin = to_window(block_x + bounds.x, block_y + bounds.y);
        let node_bounds = Bounds::new(origin, size(px(bounds.width), px(bounds.height)));
        window.paint_quad(quad(
            node_bounds,
            Corners::all(px(pt_to_px(theme.ui.card_radius, zoom))),
            theme.ui.card_background,
            Edges::all(px(1.0)),
            theme.ui.card_border,
            BorderStyle::Solid,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_table_chrome(
    table: &GpuiTableLayout,
    block_id: BlockId,
    origin_x: f32,
    origin_y: f32,
    zoom: f32,
    controls: &BlockChromeControls,
    viewport_bounds: Bounds<Pixels>,
    chrome_custom_nodes: &mut HashMap<BlockId, PrepaintedCustomChrome>,
    table_paint_cells: &TablePaintCells,
    theme: &RichTheme,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let border_color = theme.resolve_table_border(table.border_style.color);
    let border_width = pt_to_px(table.border_style.width_pt, zoom).max(1.0);
    for cell in table_paint_cells.iter(block_id, table) {
        let cell_origin = to_window(origin_x + cell.rect.x, origin_y + cell.rect.y);
        let cell_bounds = Bounds::new(cell_origin, size(px(cell.rect.width), px(cell.rect.height)));
        let fill_color = cell.background.map(rgba_to_hsla).unwrap_or_else(|| {
            if cell.is_header {
                theme.blocks.table_header_background
            } else {
                theme.blocks.table_cell_background
            }
        });
        window.paint_quad(quad(
            cell_bounds,
            Corners::all(px(0.0)),
            fill_color,
            Edges::all(px(border_width)),
            border_color,
            BorderStyle::Solid,
        ));
        let nested_controls = controls.nested();
        for child in &cell.children {
            paint_block_chrome(
                &child.layout,
                origin_x + cell.rect.x + child.x,
                origin_y + cell.rect.y + child.y,
                zoom,
                &nested_controls,
                viewport_bounds,
                chrome_custom_nodes,
                table_paint_cells,
                theme,
                to_window,
                window,
                cx,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_block_chrome(
    layout: &BlockLayout<GpuiGlyphBackend>,
    block_x: f32,
    block_y: f32,
    zoom: f32,
    controls: &BlockChromeControls,
    viewport_bounds: Bounds<Pixels>,
    chrome_custom_nodes: &mut HashMap<BlockId, PrepaintedCustomChrome>,
    table_paint_cells: &TablePaintCells,
    theme: &RichTheme,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    match &layout.kind {
        BlockLayoutKind::Paragraph(_) => {}
        BlockLayoutKind::Heading {
            collapsed,
            chevron_rect,
            ..
        } => {
            if !controls.heading_chevrons {
                return;
            }
            let collapsed = controls
                .heading_collapse_overrides
                .get(&layout.id)
                .copied()
                .unwrap_or(*collapsed);
            let symbol = if collapsed { "▸" } else { "▾" };
            let glyph_origin = to_window(
                block_x + chevron_rect.x + pt_to_px(2.0, zoom),
                block_y + chevron_rect.y + pt_to_px(1.0, zoom),
            );
            paint_small_label(
                symbol,
                glyph_origin,
                pt_to_px(11.5, zoom),
                theme.canvas.muted_text,
                &theme.ui.font_family,
                window,
                cx,
            );
        }
        BlockLayoutKind::ListItem {
            marker,
            checked,
            marker_origin,
            checkbox_rect,
            paragraph,
        } => {
            let first_line = paragraph.lines.first();
            if let Some(is_checked) = checked {
                // Draw vector checkbox quads using the exact layout `checkbox_rect` so painting and hit-testing match.
                let rect = checkbox_rect.unwrap_or_else(|| {
                    let box_size = pt_to_px(10.5, zoom);
                    let center_y = first_line
                        .map(|line| line.baseline_y - line.ascent * 0.38)
                        .unwrap_or(marker_origin.y - box_size * 0.5);
                    Rect::new(
                        marker_origin.x,
                        center_y - box_size * 0.5,
                        box_size,
                        box_size,
                    )
                });
                let box_origin = to_window(block_x + rect.x, block_y + rect.y);
                let box_bounds = Bounds::new(box_origin, size(px(rect.width), px(rect.height)));
                let (background, border) = if *is_checked {
                    (
                        theme.blocks.checkbox_checked_background,
                        theme.blocks.checkbox_checked_background,
                    )
                } else {
                    (
                        theme.blocks.checkbox_unchecked_background,
                        theme.blocks.checkbox_unchecked_border,
                    )
                };
                window.paint_quad(quad(
                    box_bounds,
                    Corners::all(px(pt_to_px(theme.blocks.checkbox_radius, zoom))),
                    background,
                    Edges::all(px(1.25)),
                    border,
                    BorderStyle::Solid,
                ));
                if *is_checked {
                    let inset = rect.width * 0.28;
                    let inner_origin =
                        to_window(block_x + rect.x + inset, block_y + rect.y + inset);
                    let inner_size = (rect.width - 2.0 * inset).max(2.0);
                    window.paint_quad(quad(
                        Bounds::new(inner_origin, size(px(inner_size), px(inner_size))),
                        Corners::all(px(1.0)),
                        theme.blocks.checkbox_checked_foreground,
                        Edges::all(px(0.0)),
                        gpui_kit::transparent_black(),
                        BorderStyle::Solid,
                    ));
                }
            } else {
                let line_top = first_line.map(|line| line.rect.y).unwrap_or(0.0);
                let origin = to_window(block_x + marker_origin.x, block_y + line_top + 1.0);
                paint_small_label(
                    marker,
                    origin,
                    pt_to_px(11.0, zoom),
                    theme.canvas.muted_text,
                    &theme.ui.font_family,
                    window,
                    cx,
                );
            }
        }
        BlockLayoutKind::Blockquote { bar_rect, children } => {
            let bar_origin = to_window(block_x + bar_rect.x, block_y + bar_rect.y);
            window.paint_quad(quad(
                Bounds::new(bar_origin, size(px(bar_rect.width), px(bar_rect.height))),
                Corners::all(px(theme.blocks.blockquote_rail_radius.max(0.0))),
                theme.blocks.blockquote_rail,
                Edges::all(px(0.0)),
                gpui_kit::transparent_black(),
                BorderStyle::Solid,
            ));
            let nested_controls = controls.nested();
            for child in children {
                paint_block_chrome(
                    &child.layout,
                    block_x + child.x,
                    block_y + child.y,
                    zoom,
                    &nested_controls,
                    viewport_bounds,
                    chrome_custom_nodes,
                    table_paint_cells,
                    theme,
                    to_window,
                    window,
                    cx,
                );
            }
        }
        BlockLayoutKind::FootnoteBody {
            label,
            show_divider,
            divider_y,
            children,
        } => {
            if *show_divider {
                let thickness = theme.blocks.rule_thickness.max(1.0);
                let rule_width = pt_to_px(84.0, zoom).min(layout.width);
                let line_origin = to_window(block_x, block_y + *divider_y);
                window.paint_quad(fill(
                    Bounds::new(line_origin, size(px(rule_width), px(thickness))),
                    theme.blocks.rule_color,
                ));
            }
            if !label.is_empty() {
                let first_y = children.first().map_or(0.0, |child| child.y);
                let origin = to_window(block_x, block_y + first_y + pt_to_px(1.5, zoom));
                paint_small_label(
                    label,
                    origin,
                    pt_to_px(9.5, zoom),
                    theme.blocks.footnote_label,
                    &theme.ui.font_family,
                    window,
                    cx,
                );
            }
            let nested_controls = controls.nested();
            for child in children {
                paint_block_chrome(
                    &child.layout,
                    block_x + child.x,
                    block_y + child.y,
                    zoom,
                    &nested_controls,
                    viewport_bounds,
                    chrome_custom_nodes,
                    table_paint_cells,
                    theme,
                    to_window,
                    window,
                    cx,
                );
            }
        }
        BlockLayoutKind::CodeBlock {
            language,
            frame_rect,
            copy_button_rect,
            delete_button_rect,
            language_rect,
            ..
        } => {
            let frame_origin = to_window(block_x + frame_rect.x, block_y + frame_rect.y);
            window.paint_quad(quad(
                Bounds::new(
                    frame_origin,
                    size(px(frame_rect.width), px(frame_rect.height)),
                ),
                Corners::all(px(pt_to_px(theme.blocks.code_radius, zoom))),
                theme.blocks.code_background,
                Edges::all(px(1.0)),
                theme.blocks.code_border,
                BorderStyle::Solid,
            ));
            let label = language
                .as_deref()
                .or(controls.code_language.then_some("Plain text"));
            if let Some(label) = label
                && language_rect.width > 0.0
                && language_rect.height > 0.0
            {
                let font_size = pt_to_px(8.5, zoom);
                let line_height = font_size * 1.25;
                let active =
                    controls.code_language && controls.active_code_language == Some(layout.id);
                let hovered =
                    controls.code_language && controls.hovered_code_language == Some(layout.id);
                let foreground = if active {
                    theme.ui.control_active_foreground
                } else if hovered {
                    theme.ui.control_foreground
                } else {
                    theme.canvas.muted_text
                };
                let shaped =
                    shape_small_label(label, font_size, foreground, &theme.ui.font_family, window);
                let origin = to_window(block_x + language_rect.x, block_y + language_rect.y);
                let label_bounds = Bounds::new(
                    origin,
                    size(px(language_rect.width), px(language_rect.height)),
                );
                if active || hovered {
                    let (pill_bg, pill_border) = if active {
                        (
                            theme.ui.control_active_background,
                            theme.ui.control_active_border,
                        )
                    } else {
                        (
                            theme.ui.item_hover_background,
                            gpui_kit::transparent_black(),
                        )
                    };
                    window.paint_quad(quad(
                        label_bounds,
                        Corners::all(px(pt_to_px(theme.ui.control_radius, zoom))),
                        pill_bg,
                        Edges::all(px(if active { 1.0 } else { 0.0 })),
                        pill_border,
                        BorderStyle::Solid,
                    ));
                }
                let text_y = ((language_rect.height - line_height) * 0.5).max(0.0);
                let text_x = pt_to_px(4.0, zoom);
                let bounds = window.content_mask().bounds.intersect(&label_bounds);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    if let Err(error) = shaped.paint(
                        origin + point(px(text_x), px(text_y)),
                        px(line_height),
                        gpui_kit::TextAlign::Left,
                        None,
                        window,
                        cx,
                    ) {
                        eprintln!("rich-gpui: failed to paint label: {error}");
                    }
                });
            }
            let is_copied = controls.copied_code_block == Some(layout.id);
            let is_hovered = controls.hovered_code_block == Some(layout.id);
            let show_controls = is_hovered
                || controls.pinned_block == Some(layout.id)
                || controls.active_code_language == Some(layout.id);
            if !show_controls && !is_copied {
                return;
            }
            let paint_header_button = |rect: &Rect,
                                       colors: (Hsla, Hsla, Hsla),
                                       painter: crate::gpui::icons::IconPainter,
                                       window: &mut Window| {
                let (background, border, foreground) = colors;
                let button_bounds = Bounds::new(
                    to_window(block_x + rect.x, block_y + rect.y),
                    size(px(rect.width), px(rect.height)),
                );
                window.paint_quad(quad(
                    button_bounds,
                    Corners::all(px(pt_to_px(theme.ui.control_radius, zoom))),
                    background,
                    Edges::all(px(1.0)),
                    border,
                    BorderStyle::Solid,
                ));
                let icon_side = crate::gpui::icons::block_icon_size(rect.width.min(rect.height));
                let icon_origin = to_window(
                    block_x + rect.x + (rect.width - icon_side) * 0.5,
                    block_y + rect.y + (rect.height - icon_side) * 0.5,
                );
                let icon_bounds = Bounds::new(icon_origin, size(px(icon_side), px(icon_side)));
                painter(icon_bounds, foreground, window);
            };
            if controls.code_copy {
                let colors = if is_copied {
                    (
                        theme.ui.control_active_background,
                        theme.ui.control_active_border,
                        theme.ui.control_active_foreground,
                    )
                } else {
                    (
                        if controls.hovered_code_copy == Some(layout.id) {
                            theme.ui.control_hover_background
                        } else {
                            theme.ui.control_background
                        },
                        theme.ui.control_border,
                        theme.ui.control_foreground,
                    )
                };
                let painter: crate::gpui::icons::IconPainter = if is_copied {
                    crate::gpui::icons::paint_check_icon
                } else {
                    crate::gpui::icons::paint_copy_icon
                };
                let copy_rect = if controls.code_delete {
                    copy_button_rect
                } else {
                    delete_button_rect
                };
                paint_header_button(copy_rect, colors, painter, window);
            }
            if controls.code_delete && show_controls {
                let colors = if controls.hovered_code_delete == Some(layout.id) {
                    (
                        theme.ui.danger_background,
                        theme.ui.danger_border,
                        theme.ui.danger_foreground,
                    )
                } else {
                    (
                        theme.ui.control_background,
                        theme.ui.control_border,
                        theme.ui.control_foreground,
                    )
                };
                paint_header_button(
                    delete_button_rect,
                    colors,
                    crate::gpui::icons::paint_trash_icon,
                    window,
                );
            }
        }
        BlockLayoutKind::Table(table) => {
            paint_table_chrome(
                table,
                layout.id,
                block_x,
                block_y,
                zoom,
                controls,
                viewport_bounds,
                chrome_custom_nodes,
                table_paint_cells,
                theme,
                to_window,
                window,
                cx,
            );
        }
        BlockLayoutKind::HorizontalRule { rule_y } => {
            let thickness = theme.blocks.rule_thickness.max(1.0);
            let line_origin = to_window(block_x, block_y + *rule_y - thickness * 0.5);
            window.paint_quad(fill(
                Bounds::new(line_origin, size(px(layout.width), px(thickness))),
                theme.blocks.rule_color,
            ));
        }
        BlockLayoutKind::CustomText { bounds, .. } => {
            paint_custom_chrome_or_fallback(
                layout.id,
                *bounds,
                block_x,
                block_y,
                zoom,
                viewport_bounds,
                chrome_custom_nodes,
                theme,
                to_window,
                window,
                cx,
            );
        }
        BlockLayoutKind::CustomContainer {
            bounds, children, ..
        } => {
            paint_custom_chrome_or_fallback(
                layout.id,
                *bounds,
                block_x,
                block_y,
                zoom,
                viewport_bounds,
                chrome_custom_nodes,
                theme,
                to_window,
                window,
                cx,
            );
            let nested_controls = controls.nested();
            for child in children {
                paint_block_chrome(
                    &child.layout,
                    block_x + child.x,
                    block_y + child.y,
                    zoom,
                    &nested_controls,
                    viewport_bounds,
                    chrome_custom_nodes,
                    table_paint_cells,
                    theme,
                    to_window,
                    window,
                    cx,
                );
            }
        }
        BlockLayoutKind::CustomGrid {
            bounds,
            content_origin,
            table,
            ..
        } => {
            paint_custom_chrome_or_fallback(
                layout.id,
                *bounds,
                block_x,
                block_y,
                zoom,
                viewport_bounds,
                chrome_custom_nodes,
                theme,
                to_window,
                window,
                cx,
            );
            paint_table_chrome(
                table,
                layout.id,
                block_x + content_origin.x,
                block_y + content_origin.y,
                zoom,
                controls,
                viewport_bounds,
                chrome_custom_nodes,
                table_paint_cells,
                theme,
                to_window,
                window,
                cx,
            );
        }
        BlockLayoutKind::CustomLeaf { .. } => {}
    }
}

mod paragraphs;
use paragraphs::foreground_override_for_byte;
pub(super) use paragraphs::{paint_block_foreground, paint_block_inline_backgrounds};

mod fragments;
use fragments::{paint_inline_box, paint_text_fragment};

mod custom_nodes;
pub(super) use custom_nodes::collect_pending_custom_nodes;

mod overlays;
pub(super) use overlays::shape_small_label;
pub(super) use overlays::{
    build_smart_chip_popover_element, paint_decoration_overlay, paint_ime_preedit,
    paint_selected_image_handles, paint_small_label,
};
