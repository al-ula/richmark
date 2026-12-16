use super::*;

impl InlineRenderer for InlineEquationRenderer {
    type Spec = InlineEquationSpec;

    fn measure(
        &self,
        context: InlineMeasureContext<'_, InlineEquationData>,
        _window: &Window,
    ) -> InlineBoxMetrics {
        let runtime = self.state.borrow();
        let font_size_pt = if context.font_size_pt.is_finite() && context.font_size_pt > 0.0 {
            context.font_size_pt
        } else {
            11.0
        };
        let source_hash = hash_equation_source(&context.data.source);
        let metrics_key = MetricsKey::new(source_hash, EquationDisplayMode::Inline, font_size_pt);
        let pad_x = pt_to_px(INLINE_PAD_X_PT, context.zoom);

        if let Some(&(width_pt, height_pt, depth_pt)) = runtime.metrics_cache.peek(&metrics_key) {
            return InlineBoxMetrics::baseline_with_depth(
                pt_to_px(width_pt, context.zoom) + 2.0 * pad_x,
                pt_to_px(height_pt, context.zoom),
                pt_to_px(depth_pt, context.zoom),
            );
        }

        if let Some(block_id) = context.block_id
            && let Some(last_valid) = runtime
                .last_valid_inline
                .peek(&(block_id, context.object_id))
        {
            return InlineBoxMetrics::baseline_with_depth(
                pt_to_px(last_valid.width_pt, context.zoom) + 2.0 * pad_x,
                pt_to_px(last_valid.height_pt, context.zoom),
                pt_to_px(last_valid.depth_pt, context.zoom),
            );
        }

        let estimated_w =
            estimate_inline_width_px(&context.data.source, font_size_pt, context.zoom)
                + 2.0 * pad_x;
        let estimated_h = pt_to_px(font_size_pt * 1.15, context.zoom);
        let estimated_d = pt_to_px(font_size_pt * 0.2, context.zoom);
        InlineBoxMetrics::baseline_with_depth(estimated_w, estimated_h, estimated_d)
    }

    fn render(
        &self,
        context: InlineRenderContext<'_, InlineEquationData>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        let block_id = context.block_id;
        let object_id = context.object_id;
        let zoom = context.zoom;
        let theme = context.theme;
        let font_size_pt = if context.font_size_pt.is_finite() && context.font_size_pt > 0.0 {
            context.font_size_pt
        } else {
            11.0
        };
        let resolved_color = theme.resolve_text_color(context.text_color);
        let ink_color = hsla_to_rgba(resolved_color);
        let options = EquationRenderOptions::inline(font_size_pt, ink_color);
        let options_hash = options.fingerprint();
        let source_hash = hash_equation_source(&context.data.source);
        let metrics_key = MetricsKey::new(source_hash, EquationDisplayMode::Inline, font_size_pt);
        let compile_key = CompileKey {
            source_hash,
            options_hash,
        };
        let scale_factor = window.scale_factor().max(1.0);

        let visual = self.prepare_inline_visual(
            block_id,
            object_id,
            &context.data.source,
            options,
            metrics_key,
            compile_key,
            zoom,
            scale_factor,
            cx,
        );

        let (parent_view, is_active_editor, error_message, active_editor_entity) = {
            let runtime = self.state.borrow();
            let parent = runtime.parent_view.clone();
            let active = runtime
                .active_inline_editor
                .as_ref()
                .filter(|entry| entry.block_id == block_id && entry.object_id == object_id)
                .map(|entry| entry.editor.clone());
            let err = runtime
                .inline_last_error
                .get(&(block_id, object_id))
                .cloned();
            (parent, active.is_some(), err, active)
        };

        if let Some(editor_entity) = active_editor_entity {
            editor_entity.update(cx, |editor, cx| {
                editor.sync(&context.data.source, error_message, theme, zoom, cx);
            });
        }

        let editable = parent_view
            .upgrade()
            .map(|view| view.read(cx).policy().editing.enabled)
            .unwrap_or(false);

        let pad_x = pt_to_px(INLINE_PAD_X_PT, zoom);
        let content: AnyElement = match visual {
            EquationVisual::Image {
                image,
                display_width,
                display_height,
                inline_error,
            } => {
                let image_for_paint = Arc::clone(&image);
                let mut wrapper = div().w(px(display_width)).h(px(display_height)).child(
                    canvas(
                        |_bounds, _window, _cx| {},
                        move |bounds, _state, window, _cx| {
                            if let Err(error) = window.paint_image(
                                bounds,
                                bounds,
                                Corners::all(px(0.0)),
                                image_for_paint,
                                0,
                                false,
                            ) {
                                eprintln!(
                                    "rich-gpui: failed to paint inline equation image: {error}"
                                );
                            }
                        },
                    )
                    .size_full(),
                );
                if inline_error.is_some() {
                    wrapper = wrapper
                        .border_b_1()
                        .border_color(theme.ui.danger_foreground);
                }
                wrapper.into_any_element()
            }
            EquationVisual::Loading => div()
                .text_size(px(pt_to_px(font_size_pt * 0.85, zoom)))
                .text_color(theme.canvas.muted_text)
                .child(context.data.source.clone())
                .into_any_element(),
            EquationVisual::Error(_) => div()
                .px(px(pt_to_px(3.0, zoom)))
                .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
                .bg(theme.ui.danger_background)
                .border_1()
                .border_color(theme.ui.danger_border)
                .text_size(px(pt_to_px(font_size_pt * 0.82, zoom)))
                .text_color(theme.ui.danger_foreground)
                .child(context.data.source.clone())
                .into_any_element(),
        };

        let eq_theme = EquationTheme::resolve(theme);
        let inline_hover_bg = eq_theme.inline_hover_background;
        let mut pill = div()
            .id(("inline-equation-node", (block_id.0 << 20) ^ object_id.0))
            .size_full()
            .px(px(pad_x))
            .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
            .flex()
            .items_center()
            .justify_center()
            .child(content);

        if is_active_editor {
            pill = pill
                .bg(eq_theme.inline_active_background)
                .border_1()
                .border_color(eq_theme.inline_active_border);
        } else if editable {
            pill = pill
                .cursor_pointer()
                .hover(move |style| style.bg(inline_hover_bg));
        }

        if editable {
            let parent_for_click = parent_view;
            pill = pill.on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                if let Some(view) = parent_for_click.upgrade() {
                    view.update(cx, |view, cx| {
                        view.dispatch_extension_command(
                            OpenInlineEquationEditor {
                                block_id,
                                object_id,
                            },
                            cx,
                        );
                    });
                }
                cx.stop_propagation();
            });
        }

        Some(CustomRenderOutput::Element(pill.into_any_element()))
    }

    fn plain_text(&self, data: &InlineEquationData) -> Option<String> {
        Some(format!("${}$", data.source))
    }

    fn html(&self, data: &InlineEquationData) -> Option<String> {
        let escaped = escape_html(&data.source);
        Some(format!(
            "<span class=\"math-inline\" data-latex=\"{escaped}\">${escaped}$</span>"
        ))
    }
}

pub(super) fn build_inline_equation_overlay_spec(
    block_id: BlockId,
    object_id: InlineObjectId,
    state: Rc<RefCell<EquationRuntimeState>>,
) -> OverlaySpec {
    OverlaySpec::new(
        INLINE_EQUATION_EDITOR_OVERLAY_ID,
        OverlayAnchor::InlineObject {
            block_id,
            object_id,
        },
        move |overlay_context, window, cx| {
            let source = overlay_context
                .view
                .read(cx)
                .document
                .find_block(block_id)
                .and_then(|block| block.kind.inline_content())
                .and_then(|inline| inline.object_by_id(object_id))
                .and_then(|entry| entry.object.read_data::<InlineEquationSpec>().ok())
                .map(|data| data.source.clone())
                .unwrap_or_default();

            let (editor_entity, error_message) = {
                let mut runtime = state.borrow_mut();
                let error = runtime
                    .inline_last_error
                    .get(&(block_id, object_id))
                    .cloned();
                let existing = runtime
                    .active_inline_editor
                    .as_ref()
                    .filter(|active| active.block_id == block_id && active.object_id == object_id)
                    .map(|active| active.editor.clone());
                let entity = match existing {
                    Some(entity) => entity,
                    None => {
                        let parent_weak = overlay_context.view.downgrade();
                        let initial_theme = overlay_context.theme.clone();
                        let zoom = overlay_context.zoom;
                        let entity = cx.new(|cx| {
                            InlineEquationPopoverEditor::new(
                                block_id,
                                object_id,
                                &source,
                                &initial_theme,
                                zoom,
                                parent_weak,
                                window,
                                cx,
                            )
                        });
                        runtime.active_inline_editor = Some(ActiveInlineEditor {
                            block_id,
                            object_id,
                            editor: entity.clone(),
                        });
                        entity
                    }
                };
                (entity, error)
            };

            editor_entity.update(cx, |editor, cx| {
                editor.sync(
                    &source,
                    error_message,
                    overlay_context.theme,
                    overlay_context.zoom,
                    cx,
                );
                editor.focus_editor(window, cx);
            });

            editor_entity.into_any_element()
        },
    )
    .with_placement(OverlayPlacement::below_start().with_gap_px(6.0))
    .with_z_layer(OverlayZLayer::Interactive)
    .with_dismiss_policy(OverlayDismissPolicy {
        on_outside_click: true,
        on_blur: false,
        on_scroll: false,
        on_selection_change: false,
        on_document_edit: false,
        hover_bridge: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_background_compile_and_raster(
    existing_parsed: Option<(Arc<ParsedSvg>, f32, f32, f32)>,
    source: String,
    options: EquationRenderOptions,
    metrics_key: MetricsKey,
    compile_key: CompileKey,
    max_width_px: Option<f32>,
    zoom: f32,
    scale_factor: f32,
    backend: Arc<dyn EquationBackend>,
    svg_renderer: SvgRenderer,
) -> BackgroundRenderOutcome {
    let (parsed_svg, width_pt, height_pt, depth_pt) = match existing_parsed {
        Some(existing) => existing,
        None => {
            let compiled = match backend.render_svg(&source, &options) {
                Ok(svg) => svg,
                Err(error) => {
                    return BackgroundRenderOutcome::Error { compile_key, error };
                }
            };
            let parsed = match svg_renderer.parse_svg(compiled.svg.as_bytes()) {
                Ok(parsed) => Arc::new(parsed),
                Err(error) => {
                    return BackgroundRenderOutcome::Error {
                        compile_key,
                        error: EquationRenderError::new(format!(
                            "Failed to parse compiled equation SVG: {error}"
                        )),
                    };
                }
            };
            (
                parsed,
                compiled.width_pt,
                compiled.height_pt,
                compiled.depth_pt,
            )
        }
    };

    let (display_w, display_h) = match max_width_px {
        Some(max_w) => fit_display_equation(width_pt, height_pt, max_w, zoom),
        None => (
            pt_to_px(width_pt.max(1.0), zoom),
            pt_to_px(height_pt.max(1.0), zoom),
        ),
    };
    let target_width_dev = quantize_device_px(display_w * scale_factor);
    let target_height_dev = ((display_h * scale_factor).round() as u32).max(1);
    let raster_key = RasterKey {
        source_hash: compile_key.source_hash,
        options_hash: compile_key.options_hash,
        target_width_dev,
        target_height_dev,
    };

    let device_size = GpuiSize {
        width: DevicePixels(target_width_dev.min(i32::MAX as u32) as i32),
        height: DevicePixels(target_height_dev.min(i32::MAX as u32) as i32),
    };
    match svg_renderer.render_parsed(&parsed_svg, SvgSize::ExactSize(device_size)) {
        Ok(image) => BackgroundRenderOutcome::Ready {
            metrics_key,
            compile_key,
            raster_key,
            width_pt,
            height_pt,
            depth_pt,
            parsed_svg,
            image,
        },
        Err(error) => BackgroundRenderOutcome::Error {
            compile_key,
            error: EquationRenderError::new(format!("Failed to rasterize equation SVG: {error}")),
        },
    }
}

pub(super) fn build_equation_preview_element(
    visual: EquationVisual,
    numbering_tag: Option<&str>,
    zoom: f32,
    theme: &RichTheme,
    pad_x: f32,
    pad_y: f32,
) -> AnyElement {
    let center_content: AnyElement = match visual {
        EquationVisual::Image {
            image,
            display_width,
            display_height,
            inline_error,
        } => {
            let image_for_paint = Arc::clone(&image);
            let mut column = div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(pt_to_px(4.0, zoom)))
                .child(
                    div().w(px(display_width)).h(px(display_height)).child(
                        canvas(
                            |_bounds, _window, _cx| {},
                            move |bounds, _state, window, _cx| {
                                if let Err(error) = window.paint_image(
                                    bounds,
                                    bounds,
                                    Corners::all(px(0.0)),
                                    image_for_paint,
                                    0,
                                    false,
                                ) {
                                    eprintln!("rich-gpui: failed to paint equation image: {error}");
                                }
                            },
                        )
                        .size_full(),
                    ),
                );
            if let Some(error) = inline_error {
                column = column.child(
                    div()
                        .px(px(pt_to_px(6.0, zoom)))
                        .py(px(pt_to_px(2.0, zoom)))
                        .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
                        .bg(theme.ui.danger_background)
                        .border_1()
                        .border_color(theme.ui.danger_border)
                        .text_size(px(pt_to_px(8.5, zoom)))
                        .text_color(theme.ui.danger_foreground)
                        .child(error.to_string()),
                );
            }
            column.into_any_element()
        }
        EquationVisual::Loading => div()
            .text_size(px(pt_to_px(9.5, zoom)))
            .text_color(theme.canvas.muted_text)
            .child("Rendering equation…")
            .into_any_element(),
        EquationVisual::Error(error) => div()
            .px(px(pt_to_px(8.0, zoom)))
            .py(px(pt_to_px(4.0, zoom)))
            .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
            .bg(theme.ui.danger_background)
            .border_1()
            .border_color(theme.ui.danger_border)
            .text_size(px(pt_to_px(9.0, zoom)))
            .text_color(theme.ui.danger_foreground)
            .child(format!("LaTeX error: {error}"))
            .into_any_element(),
    };

    let mut row = div()
        .relative()
        .size_full()
        .px(px(pad_x))
        .py(px(pad_y))
        .flex()
        .items_center()
        .justify_center()
        .child(center_content);

    if let Some(tag) = numbering_tag {
        row = row.child(
            div()
                .absolute()
                .right(px(pad_x))
                .text_size(px(pt_to_px(10.0, zoom)))
                .text_color(theme.canvas.muted_text)
                .child(tag.to_owned()),
        );
    }

    row.into_any_element()
}
