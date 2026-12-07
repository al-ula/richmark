use super::*;

pub(super) struct CanvasFrame<'a> {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) scroll_x: f32,
    pub(super) scroll_y: f32,
    pub(super) zoom: f32,
    pub(super) theme: &'a RichTheme,
}

impl CanvasFrame<'_> {
    fn rect_to_bounds(&self, rect: Rect) -> Bounds<Pixels> {
        Bounds::new(
            point(
                px(f32::from(self.bounds.origin.x) + rect.x - self.scroll_x),
                px(f32::from(self.bounds.origin.y) + rect.y - self.scroll_y),
            ),
            size(px(rect.width), px(rect.height)),
        )
    }
}

pub(super) struct PrepaintedCustomNodes {
    pub(super) hitbox: Hitbox,
    pub(super) handled_custom_blocks: HashSet<BlockId>,
    pub(super) handled_custom_inlines: HashSet<(BlockId, InlineObjectId)>,
    pub(super) chrome_custom_nodes: HashMap<BlockId, PrepaintedCustomChrome>,
    pub(super) hosted_custom_elements: Vec<(Bounds<Pixels>, AnyElement)>,
    pub(super) direct_custom_paints: Vec<(Bounds<Pixels>, DirectPaintCallback)>,
}

pub(super) struct AnchoredOverlays {
    pub(super) pending_chip_popover: Option<(ActiveSmartChipPopover, Rect)>,
    pub(super) smart_chip_popover_renderer: Option<SmartChipPopoverRenderer>,
    pub(super) dropdown_menu_renderer: Option<DropdownMenuRenderer>,
    pub(super) pending_overlays: Vec<PendingAnchoredOverlay>,
}

impl RichDocumentElement {
    pub(super) fn prepaint_custom_nodes(
        &self,
        pending_custom_blocks: Vec<PendingCustomBlock>,
        pending_custom_inlines: Vec<PendingCustomInline>,
        hovered_image_trigger: Option<(crate::gpui::view::SelectedInlineImage, Rect, bool, bool)>,
        frame: &CanvasFrame<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> PrepaintedCustomNodes {
        let mut handled_custom_blocks = HashSet::new();
        let mut handled_custom_inlines = HashSet::new();
        let mut chrome_custom_nodes = HashMap::new();
        let mut hosted_custom_elements = Vec::new();
        let mut direct_custom_paints = Vec::new();
        let mut foreground_custom_blocks = Vec::new();
        let mut frame_diagnostics = Vec::new();

        // Prepaint Layer 1 custom chrome elements before the document hitbox so clicks inside
        // custom text, container, and grid blocks hit the document canvas for text selection and editing.
        for custom_block in pending_custom_blocks {
            if !custom_block.is_chrome {
                foreground_custom_blocks.push(custom_block);
                continue;
            }
            let node_bounds = frame.rect_to_bounds(custom_block.canvas_rect);
            match custom_block.renderer.render(
                ErasedBlockRenderContext {
                    shape: custom_block.shape,
                    block_id: custom_block.block_id,
                    kind: &custom_block.kind,
                    data: &custom_block.data,
                    bounds: node_bounds,
                    chrome: custom_block.chrome,
                    zoom: frame.zoom,
                    theme: frame.theme,
                },
                window,
                cx,
            ) {
                BlockCallbackResult::Ok(Some(output)) => {
                    handled_custom_blocks.insert(custom_block.block_id);
                    let prepainted = match output {
                        CustomRenderOutput::Element(mut element) => {
                            let available = size(
                                AvailableSpace::Definite(node_bounds.size.width),
                                AvailableSpace::Definite(node_bounds.size.height),
                            );
                            element.prepaint_as_root(node_bounds.origin, available, window, cx);
                            PrepaintedCustomChrome::Element(node_bounds, element)
                        }
                        CustomRenderOutput::DirectPaint(callback) => {
                            PrepaintedCustomChrome::DirectPaint(node_bounds, callback)
                        }
                    };
                    chrome_custom_nodes.insert(custom_block.block_id, prepainted);
                }
                BlockCallbackResult::Ok(None) => {}
                BlockCallbackResult::Invalid(detail) => {
                    frame_diagnostics.push(ExtensionDiagnostic {
                        target: ExtensionNodeTarget::Block {
                            block_id: custom_block.block_id,
                        },
                        kind: custom_block.kind,
                        detail,
                    });
                }
            }
        }

        let hitbox = window.insert_hitbox(frame.bounds, HitboxBehavior::Normal);

        // Prepaint hosted GPUI `AnyElement` leaf and inline children after the document hitbox so
        // interactive widgets receive pointer events above the document canvas.
        for custom_block in foreground_custom_blocks {
            let node_bounds = frame.rect_to_bounds(custom_block.canvas_rect);
            match custom_block.renderer.render(
                ErasedBlockRenderContext {
                    shape: custom_block.shape,
                    block_id: custom_block.block_id,
                    kind: &custom_block.kind,
                    data: &custom_block.data,
                    bounds: node_bounds,
                    chrome: custom_block.chrome,
                    zoom: frame.zoom,
                    theme: frame.theme,
                },
                window,
                cx,
            ) {
                BlockCallbackResult::Ok(Some(output)) => {
                    handled_custom_blocks.insert(custom_block.block_id);
                    match output {
                        CustomRenderOutput::Element(mut element) => {
                            let available = size(
                                AvailableSpace::Definite(node_bounds.size.width),
                                AvailableSpace::Definite(node_bounds.size.height),
                            );
                            element.prepaint_as_root(node_bounds.origin, available, window, cx);
                            hosted_custom_elements.push((node_bounds, element));
                        }
                        CustomRenderOutput::DirectPaint(callback) => {
                            direct_custom_paints.push((node_bounds, callback));
                        }
                    }
                }
                BlockCallbackResult::Ok(None) => {}
                BlockCallbackResult::Invalid(detail) => {
                    frame_diagnostics.push(ExtensionDiagnostic {
                        target: ExtensionNodeTarget::Block {
                            block_id: custom_block.block_id,
                        },
                        kind: custom_block.kind,
                        detail,
                    });
                }
            }
        }

        for custom_inline in pending_custom_inlines {
            let node_bounds = frame.rect_to_bounds(custom_inline.canvas_rect);
            match custom_inline.renderer.render(
                ErasedInlineRenderContext {
                    block_id: custom_inline.block_id,
                    object_id: custom_inline.object_id,
                    kind: &custom_inline.kind,
                    data: &custom_inline.data,
                    bounds: node_bounds,
                    font_size_pt: custom_inline.font_size_pt,
                    text_color: custom_inline.text_color,
                    zoom: frame.zoom,
                    theme: frame.theme,
                },
                window,
                cx,
            ) {
                InlineCallbackResult::Ok(Some(output)) => {
                    handled_custom_inlines
                        .insert((custom_inline.block_id, custom_inline.object_id));
                    match output {
                        CustomRenderOutput::Element(mut element) => {
                            let available = size(
                                AvailableSpace::Definite(node_bounds.size.width),
                                AvailableSpace::Definite(node_bounds.size.height),
                            );
                            element.prepaint_as_root(node_bounds.origin, available, window, cx);
                            hosted_custom_elements.push((node_bounds, element));
                        }
                        CustomRenderOutput::DirectPaint(callback) => {
                            direct_custom_paints.push((node_bounds, callback));
                        }
                    }
                }
                InlineCallbackResult::Ok(None) => {}
                InlineCallbackResult::Invalid(detail) => {
                    frame_diagnostics.push(ExtensionDiagnostic {
                        target: ExtensionNodeTarget::Inline {
                            block_id: custom_inline.block_id,
                            object_id: custom_inline.object_id,
                        },
                        kind: custom_inline.kind,
                        detail,
                    });
                }
            }
        }

        if let Some((hovered, image_rect, can_zoom, can_delete)) = hovered_image_trigger {
            let image_bounds = frame.rect_to_bounds(image_rect);
            let trigger_id = hovered
                .block_id
                .0
                .wrapping_mul(1024)
                .wrapping_add(hovered.object_id.0);
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(pt_to_px(4.0, frame.zoom)));
            if can_zoom {
                let zoom_view = self.view.downgrade();
                row = row.child(
                    crate::gpui::overlay::zoom_viewer::build_zoom_trigger_button(
                        ("image-zoom-open", trigger_id),
                        frame.zoom,
                        frame.theme,
                        move |_window, cx| {
                            if let Some(view) = zoom_view.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.open_image_zoom_overlay(
                                        hovered.block_id,
                                        hovered.object_id,
                                        cx,
                                    );
                                });
                            }
                        },
                    ),
                );
            }
            if can_delete {
                let delete_view = self.view.downgrade();
                row = row.child(
                    crate::gpui::overlay::zoom_viewer::build_media_trigger_button(
                        ("image-delete", trigger_id),
                        crate::gpui::icons::paint_trash_icon,
                        (
                            frame.theme.ui.danger_background,
                            frame.theme.ui.danger_border,
                            frame.theme.ui.danger_foreground,
                        ),
                        frame.zoom,
                        frame.theme,
                        move |_window, cx| {
                            if let Some(view) = delete_view.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.hovered_image = None;
                                    view.dispatch_command(
                                        crate::model::command::RichCommand::DeleteInlineObject {
                                            block_id: hovered.block_id,
                                            object_id: hovered.object_id,
                                        },
                                        cx,
                                    );
                                });
                            }
                        },
                    ),
                );
            }
            let mut button = row.into_any_element();
            let measured = button.layout_as_root(
                size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                window,
                cx,
            );
            let inset = pt_to_px(8.0, frame.zoom).max(6.0);
            let btn_w: f32 = measured.width.into();
            let btn_h: f32 = measured.height.into();
            let img_x: f32 = image_bounds.origin.x.into();
            let img_y: f32 = image_bounds.origin.y.into();
            let img_w: f32 = image_bounds.size.width.into();
            let img_h: f32 = image_bounds.size.height.into();
            let origin = point(
                px((img_x + img_w - btn_w - inset).max(img_x + 2.0)),
                px((img_y + inset).min((img_y + img_h - btn_h - 2.0).max(img_y + 2.0))),
            );
            let button_bounds = Bounds {
                origin,
                size: measured,
            };
            button.prepaint_as_root(
                origin,
                size(
                    AvailableSpace::Definite(measured.width),
                    AvailableSpace::Definite(measured.height),
                ),
                window,
                cx,
            );
            hosted_custom_elements.push((button_bounds, button));
        }

        self.view.update(cx, |view, _| {
            view.extension_diagnostics = frame_diagnostics;
        });

        PrepaintedCustomNodes {
            hitbox,
            handled_custom_blocks,
            handled_custom_inlines,
            chrome_custom_nodes,
            hosted_custom_elements,
            direct_custom_paints,
        }
    }

    pub(super) fn prepaint_overlays(
        &self,
        overlays: AnchoredOverlays,
        frame: &CanvasFrame<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<(OverlayId, Rect, Rect)> {
        let AnchoredOverlays {
            pending_chip_popover,
            smart_chip_popover_renderer,
            dropdown_menu_renderer,
            pending_overlays,
        } = overlays;
        let bounds = frame.bounds;
        let origin_x: f32 = bounds.origin.x.into();
        let origin_y: f32 = bounds.origin.y.into();
        let viewport_width: f32 = bounds.size.width.into();
        let viewport_height: f32 = bounds.size.height.into();
        let window_viewport = window.viewport_size();
        let window_clamp_rect = Rect::new(
            0.0,
            0.0,
            window_viewport.width.into(),
            window_viewport.height.into(),
        );
        let viewport_clamp_rect = Rect::new(origin_x, origin_y, viewport_width, viewport_height);

        if let Some((popover, anchor_rect)) = pending_chip_popover {
            let dropdown = crate::gpui::view::components::build_dropdown_options(
                &popover,
                self.view.clone(),
                frame.theme,
                frame.zoom,
                dropdown_menu_renderer.as_ref(),
                window,
                cx,
            );
            let anchor_bounds = frame.rect_to_bounds(anchor_rect);
            let anchor_window_rect = Rect::new(
                anchor_bounds.origin.x.into(),
                anchor_bounds.origin.y.into(),
                anchor_bounds.size.width.into(),
                anchor_bounds.size.height.into(),
            );
            let placement = OverlayPlacement::below_start();

            let (inner, fixed_size) = match dropdown {
                Some((menu, _, true)) => (menu, None),
                Some((menu, count, false)) => (
                    menu,
                    Some((224.0f32, (14.0 + count as f32 * 29.0).min(240.0))),
                ),
                None => {
                    if let Some(custom_renderer) = &smart_chip_popover_renderer {
                        let context = SmartChipPopoverContext {
                            popover: &popover,
                            view: self.view.clone(),
                            theme: frame.theme,
                            zoom: frame.zoom,
                        };
                        (custom_renderer(&context, window, cx), None)
                    } else {
                        let popover_w = 224.0f32;
                        let popover_h = 84.0f32;
                        (
                            build_smart_chip_popover_element(
                                &popover,
                                frame.theme,
                                self.view.clone(),
                                popover_w,
                                popover_h,
                            ),
                            Some((popover_w, popover_h)),
                        )
                    }
                }
            };

            let mut wrapped = div()
                .on_mouse_down(MouseButton::Left, |_, _window, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _window, cx| cx.stop_propagation())
                .on_scroll(|_, _window, cx| cx.stop_propagation())
                .child(inner)
                .into_any_element();
            let popover_size = if let Some((width, height)) = fixed_size {
                wrapped.layout_as_root(
                    size(
                        AvailableSpace::Definite(px(width)),
                        AvailableSpace::Definite(px(height)),
                    ),
                    window,
                    cx,
                );
                crate::layout::geometry::Size::new(width, height)
            } else {
                let measured = wrapped.layout_as_root(
                    size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                    window,
                    cx,
                );
                crate::layout::geometry::Size::new(
                    f32::from(measured.width).max(1.0),
                    f32::from(measured.height).max(1.0),
                )
            };
            let origin = resolve_overlay_origin(
                anchor_window_rect,
                popover_size,
                window_clamp_rect,
                placement,
            );
            window.defer_draw(
                wrapped,
                point(px(origin.x), px(origin.y)),
                OverlayZLayer::Passive.deferred_priority(),
                None,
            );
        }

        let mut hover_bridges = Vec::new();
        let mut expired_hover_overlays = Vec::new();
        for overlay in pending_overlays {
            if overlay.full_viewport {
                let (target_rect, content_mask) = if overlay.placement.clamp_to_window {
                    (window_clamp_rect, None)
                } else {
                    (viewport_clamp_rect, Some(ContentMask { bounds }))
                };
                let target_bounds = Bounds {
                    origin: point(px(target_rect.x), px(target_rect.y)),
                    size: gpui_kit::size(
                        px(target_rect.width.max(1.0)),
                        px(target_rect.height.max(1.0)),
                    ),
                };
                let inner = (overlay.render)(
                    &OverlayRenderContext {
                        id: &overlay.id,
                        view: self.view.clone(),
                        anchor_bounds: target_bounds,
                        viewport_bounds: target_bounds,
                        theme: frame.theme,
                        zoom: frame.zoom,
                    },
                    window,
                    cx,
                );
                let mut wrapped = div()
                    .size_full()
                    .on_mouse_down(MouseButton::Left, |_, _window, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _window, cx| cx.stop_propagation())
                    .on_scroll(|_, _window, cx| cx.stop_propagation())
                    .child(inner)
                    .into_any_element();
                wrapped.layout_as_root(
                    size(
                        AvailableSpace::Definite(target_bounds.size.width),
                        AvailableSpace::Definite(target_bounds.size.height),
                    ),
                    window,
                    cx,
                );
                window.defer_draw(
                    wrapped,
                    target_bounds.origin,
                    overlay.z_layer.deferred_priority(),
                    content_mask,
                );
                continue;
            }

            let anchor_bounds = frame.rect_to_bounds(overlay.anchor_rect);
            let anchor_window_rect = Rect::new(
                anchor_bounds.origin.x.into(),
                anchor_bounds.origin.y.into(),
                anchor_bounds.size.width.into(),
                anchor_bounds.size.height.into(),
            );
            let inner = (overlay.render)(
                &OverlayRenderContext {
                    id: &overlay.id,
                    view: self.view.clone(),
                    anchor_bounds,
                    viewport_bounds: bounds,
                    theme: frame.theme,
                    zoom: frame.zoom,
                },
                window,
                cx,
            );
            let mut wrapped = div()
                .on_mouse_down(MouseButton::Left, |_, _window, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _window, cx| cx.stop_propagation())
                .on_scroll(|_, _window, cx| cx.stop_propagation())
                .child(inner)
                .into_any_element();
            let measured = wrapped.layout_as_root(
                size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                window,
                cx,
            );
            let overlay_size = crate::layout::geometry::Size::new(
                f32::from(measured.width).max(1.0),
                f32::from(measured.height).max(1.0),
            );
            let (clamp_rect, content_mask) = if overlay.placement.clamp_to_window {
                (window_clamp_rect, None)
            } else {
                (viewport_clamp_rect, Some(ContentMask { bounds }))
            };
            let origin = resolve_overlay_origin(
                anchor_window_rect,
                overlay_size,
                clamp_rect,
                overlay.placement,
            );
            if overlay.hover_bridge {
                let popup = Rect::new(origin.x, origin.y, overlay_size.width, overlay_size.height);
                let mouse = window.mouse_position();
                let pointer = crate::layout::geometry::Point::new(mouse.x.into(), mouse.y.into());
                if !is_pointer_in_hover_bridge(anchor_window_rect, popup, pointer)
                    && !self.view.read(cx).canvas_drag_allowed()
                {
                    expired_hover_overlays.push(overlay.id);
                    continue;
                }
                hover_bridges.push((overlay.id, anchor_window_rect, popup));
            }
            window.defer_draw(
                wrapped,
                point(px(origin.x), px(origin.y)),
                overlay.z_layer.deferred_priority(),
                content_mask,
            );
        }
        if !expired_hover_overlays.is_empty() {
            self.view.update(cx, |view, _| {
                for id in &expired_hover_overlays {
                    view.overlays.remove(id);
                }
            });
        }
        hover_bridges
    }
}
