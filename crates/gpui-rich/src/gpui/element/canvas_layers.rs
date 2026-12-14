use super::*;

impl RichDocumentElement {
    pub(super) fn paint_canvas(
        &mut self,
        bounds: Bounds<Pixels>,
        prepaint: &mut RichPrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_cursor_style(prepaint.cursor_style, &prepaint.hitbox);
        if prepaint.editable {
            window.handle_input(
                &prepaint.focus_handle,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
            if prepaint.focused {
                let anchor_key = prepaint.caret_rect.map(|rect| {
                    (
                        rect.x.round() as i32,
                        rect.y.round() as i32,
                        prepaint.scroll_x.round() as i32,
                        prepaint.scroll_y.round() as i32,
                    )
                });
                let moved = self.view.update(cx, |view, _| {
                    view.last_ime_anchor.replace(anchor_key) != Some(anchor_key)
                });
                if moved {
                    window.invalidate_character_coordinates();
                }
            }
        }
        if !prepaint.hover_bridges.is_empty() {
            let bridges = std::mem::take(&mut prepaint.hover_bridges);
            let view = self.view.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != gpui_kit::DispatchPhase::Capture || event.dragging() {
                    return;
                }
                let pointer = crate::layout::geometry::Point::new(
                    f32::from(event.position.x),
                    f32::from(event.position.y),
                );
                view.update(cx, |view, cx| {
                    let mut changed = false;
                    for (id, anchor, popup) in &bridges {
                        if !is_pointer_in_hover_bridge(*anchor, *popup, pointer) {
                            changed |= view.remove_overlay_without_notify(id);
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                });
            });
        }
        RichDocumentView::register_canvas_pointer_handlers(&self.view, prepaint.hitbox.id, window);

        let origin_x: f32 = bounds.origin.x.into();
        let origin_y: f32 = bounds.origin.y.into();
        let viewport_height: f32 = bounds.size.height.into();
        let canvas_to_window = |canvas_x: f32, canvas_y: f32| -> Point<Pixels> {
            point(
                px(origin_x + canvas_x - prepaint.scroll_x),
                px(origin_y + canvas_y - prepaint.scroll_y),
            )
        };

        let theme = &prepaint.theme;

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // Layer 0: Fluid canvas backdrop, continuous paper sheet, or discrete print pages.
            if let Some(paged) = prepaint.horizontal.paged_sheet {
                if theme.canvas.desk_background.a > 0.0 {
                    window.paint_quad(fill(bounds, theme.canvas.desk_background));
                }
                let page_count = paged.page_count_for_height(prepaint.total_height);
                let stride = paged.page_stride().max(1.0);
                let first_visible = ((prepaint.scroll_y - paged.top_y) / stride)
                    .floor()
                    .max(0.0) as usize;
                let last_visible = (((prepaint.scroll_y + viewport_height - paged.top_y) / stride)
                    .floor()
                    .max(0.0) as usize)
                    .min(page_count.saturating_sub(1));
                let sheet_radius = Corners::all(px(theme.paper.radius.max(0.0)));
                let border_width = theme.paper.border_width.max(0.0);
                let border_color = if border_width > 0.0 {
                    theme.paper.border
                } else {
                    gpui_kit::transparent_black()
                };
                for page_index in first_visible..=last_visible {
                    let sheet_origin = canvas_to_window(paged.x, paged.page_top_y(page_index));
                    let sheet_bounds =
                        Bounds::new(sheet_origin, size(px(paged.width), px(paged.page_height)));
                    if !theme.paper.shadow.is_empty() {
                        window.paint_drop_shadows(sheet_bounds, sheet_radius, &theme.paper.shadow);
                    }
                    if theme.canvas.surface_background.a > 0.0 || border_width > 0.0 {
                        window.paint_quad(quad(
                            sheet_bounds,
                            sheet_radius,
                            theme.canvas.surface_background,
                            Edges::all(px(border_width)),
                            border_color,
                            BorderStyle::Solid,
                        ));
                    }
                }
            } else if let Some(sheet) = prepaint.horizontal.paper_sheet {
                if theme.canvas.desk_background.a > 0.0 {
                    window.paint_quad(fill(bounds, theme.canvas.desk_background));
                }

                let sheet_height = sheet.resolve_height(prepaint.total_height, viewport_height);
                let sheet_origin = canvas_to_window(sheet.x, sheet.top_y);
                let sheet_bounds =
                    Bounds::new(sheet_origin, size(px(sheet.width), px(sheet_height)));
                let sheet_radius = Corners::all(px(theme.paper.radius.max(0.0)));
                if !theme.paper.shadow.is_empty() {
                    window.paint_drop_shadows(sheet_bounds, sheet_radius, &theme.paper.shadow);
                }
                let border_width = theme.paper.border_width.max(0.0);
                let border_color = if border_width > 0.0 {
                    theme.paper.border
                } else {
                    gpui_kit::transparent_black()
                };
                if theme.canvas.surface_background.a > 0.0 || border_width > 0.0 {
                    window.paint_quad(quad(
                        sheet_bounds,
                        sheet_radius,
                        theme.canvas.surface_background,
                        Edges::all(px(border_width)),
                        border_color,
                        BorderStyle::Solid,
                    ));
                }
            } else if theme.canvas.surface_background.a > 0.0 {
                window.paint_quad(fill(bounds, theme.canvas.surface_background));
            }

            // Layer 1: Block chrome (tables, blockquotes, code frames, rules, list markers, chevrons, custom chrome).
            for visible in &prepaint.visible_blocks {
                paint_block_chrome(
                    &visible.layout,
                    visible.x,
                    visible.y,
                    prepaint.zoom,
                    &prepaint.chrome_controls,
                    bounds,
                    &mut prepaint.chrome_custom_nodes,
                    &prepaint.table_paint_cells,
                    theme,
                    &canvas_to_window,
                    window,
                    cx,
                );
            }

            // Layer 2: Ephemeral decoration highlights (find/comments) and active selection highlights.
            for decoration in &prepaint.block_decorations {
                let rect = decoration.rect;
                let bounds = Bounds::new(
                    canvas_to_window(rect.x, rect.y),
                    size(px(rect.width), px(rect.height)),
                );
                if let Some(color) = decoration.highlight {
                    window.paint_quad(fill(bounds, theme.resolve_inline_background(color, false)));
                }
                if let Some(color) = decoration.outline {
                    window.paint_quad(outline(bounds, rgba_to_hsla(color), BorderStyle::Solid));
                }
            }
            for (rect, is_active) in &prepaint.search_match_highlights {
                let top_left = canvas_to_window(rect.x, rect.y);
                let highlight_color = if *is_active {
                    theme.canvas.search_active_match_background
                } else {
                    theme.canvas.search_match_background
                };
                window.paint_quad(fill(
                    Bounds::new(top_left, size(px(rect.width), px(rect.height))),
                    highlight_color,
                ));
            }
            for (rect, color) in &prepaint.decoration_highlights {
                let top_left = canvas_to_window(rect.x, rect.y);
                window.paint_quad(fill(
                    Bounds::new(top_left, size(px(rect.width), px(rect.height))),
                    theme.resolve_inline_background(*color, false),
                ));
            }
            for rect in &prepaint.selection_rects {
                let top_left = canvas_to_window(rect.x, rect.y);
                window.paint_quad(fill(
                    Bounds::new(top_left, size(px(rect.width), px(rect.height))),
                    theme.canvas.selection_background,
                ));
            }

            // Layer 3: Inline backgrounds (highlight colors and inline code pills).
            for visible in &prepaint.visible_blocks {
                paint_block_inline_backgrounds(
                    &visible.layout,
                    visible.x,
                    visible.y,
                    prepaint.zoom,
                    &prepaint.table_paint_cells,
                    theme,
                    &canvas_to_window,
                    window,
                );
            }

            // Layer 4: Foreground glyphs, decorations, inline objects, and custom node extensions.
            for visible in &prepaint.visible_blocks {
                paint_block_foreground(
                    &visible.layout,
                    visible.x,
                    visible.y,
                    prepaint.zoom,
                    prepaint.debug_overlay,
                    theme,
                    &prepaint.block_inline_decorations,
                    &prepaint.image_assets,
                    &prepaint.handled_custom_blocks,
                    &prepaint.handled_custom_inlines,
                    &prepaint.table_paint_cells,
                    &canvas_to_window,
                    window,
                    cx,
                );
            }
            for (node_bounds, paint_callback) in prepaint.direct_custom_paints.drain(..) {
                paint_callback(node_bounds, theme, window, cx);
            }
            for (node_bounds, mut element) in prepaint.hosted_custom_elements.drain(..) {
                let clipped_mask = bounds.intersect(&node_bounds);
                window.with_content_mask(
                    Some(ContentMask {
                        bounds: clipped_mask,
                    }),
                    |window| {
                        element.paint(window, cx);
                    },
                );
            }
            for decoration in &prepaint.block_decorations {
                if let Some(placeholder) = &decoration.placeholder {
                    paint_small_label(
                        &placeholder.text,
                        canvas_to_window(placeholder.x, placeholder.y),
                        placeholder.font_size_px,
                        theme.canvas.muted_text,
                        &theme.ui.font_family,
                        window,
                        cx,
                    );
                }
                if let Some((rect, label)) = &decoration.gutter {
                    let origin = canvas_to_window(rect.x, rect.y);
                    let bounds = window
                        .content_mask()
                        .bounds
                        .intersect(&Bounds::new(origin, size(px(rect.width), px(rect.height))));
                    if bounds.size.width > px(0.0) && bounds.size.height > px(0.0) {
                        let font_size = pt_to_px(9.0, prepaint.zoom);
                        let line_height = font_size * 1.25;
                        let right_gap = pt_to_px(10.0, prepaint.zoom);
                        let color = if decoration.highlight.is_some() {
                            theme.canvas.text
                        } else {
                            theme.canvas.muted_text
                        };
                        let shaped = shape_small_label(
                            label,
                            font_size,
                            color,
                            &theme.ui.mono_font_family,
                            window,
                        );
                        let label_x = (rect.width - right_gap - f32::from(shaped.width)).max(0.0);
                        let label_y = ((rect.height - line_height) * 0.5).max(0.0);
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            if let Err(error) = shaped.paint(
                                origin + point(px(label_x), px(label_y)),
                                px(line_height),
                                gpui_kit::TextAlign::Left,
                                None,
                                window,
                                cx,
                            ) {
                                eprintln!("rich-gpui: failed to paint gutter label: {error}");
                            }
                        });
                    }
                }
            }
            if let Some(placeholder) = &prepaint.placeholder {
                let origin = canvas_to_window(placeholder.x, placeholder.y);
                paint_small_label(
                    placeholder.text.as_ref(),
                    origin,
                    placeholder.font_size_px,
                    theme.canvas.muted_text,
                    &theme.ui.font_family,
                    window,
                    cx,
                );
            }

            // Layer 5: Ephemeral decoration overlays (ghost text, remote carets), image handles,
            // table column resize guide, active caret/IME preedit, smart chip popovers, and scrollbars.
            for overlay in &prepaint.decoration_overlays {
                paint_decoration_overlay(
                    overlay,
                    prepaint.zoom,
                    theme,
                    &canvas_to_window,
                    window,
                    cx,
                );
            }
            if let Some(guide) = &prepaint.column_divider_guide {
                let guide_w = if guide.dragging { 2.5 } else { 2.0 };
                let guide_color = if guide.dragging {
                    theme.canvas.accent
                } else {
                    theme.canvas.accent.alpha(0.65)
                };
                let guide_origin = canvas_to_window(guide.canvas_x - guide_w * 0.5, guide.table_y);
                window.paint_quad(fill(
                    Bounds::new(guide_origin, size(px(guide_w), px(guide.table_height))),
                    guide_color,
                ));
            }
            if let Some(guide) = prepaint.reorder_guide {
                window.paint_quad(fill(
                    Bounds::new(
                        canvas_to_window(guide.x, guide.y),
                        size(px(guide.width), px(guide.height)),
                    ),
                    theme.ui.focus_ring,
                ));
            }
            if let Some(caret) = prepaint.file_drop_caret {
                window.paint_quad(fill(
                    Bounds::new(
                        canvas_to_window(caret.x.round(), caret.y.round()),
                        size(px(theme.canvas.caret_width.max(1.0)), px(caret.height)),
                    ),
                    theme.canvas.caret_color,
                ));
            }
            if let Some(selected_img) = &prepaint.selected_image_overlay {
                paint_selected_image_handles(selected_img, theme, &canvas_to_window, window, cx);
            }
            if let Some(preedit_overlay) = &prepaint.preedit_overlay {
                paint_ime_preedit(preedit_overlay, theme, &canvas_to_window, window, cx);
            } else if let Some(caret) = prepaint.caret_rect {
                let top_left = canvas_to_window(caret.x.round(), caret.y.round());
                let caret_width = theme.canvas.caret_width.max(1.0);
                let caret_radius = theme.canvas.caret_radius.max(0.0);
                let caret_bounds =
                    Bounds::new(top_left, size(px(caret_width), px(caret.height.max(12.0))));
                if caret_radius > 0.0 {
                    window.paint_quad(quad(
                        caret_bounds,
                        Corners::all(px(caret_radius)),
                        theme.canvas.caret_color,
                        Edges::all(px(0.0)),
                        gpui_kit::transparent_black(),
                        BorderStyle::Solid,
                    ));
                } else {
                    window.paint_quad(fill(caret_bounds, theme.canvas.caret_color));
                }
            }
        });
    }
}
