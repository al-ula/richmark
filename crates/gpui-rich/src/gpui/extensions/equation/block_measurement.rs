use super::*;

pub(super) fn fit_display_equation(
    width_pt: f32,
    height_pt: f32,
    max_width_px: f32,
    zoom: f32,
) -> (f32, f32) {
    let natural_w = pt_to_px(width_pt.max(1.0), zoom);
    let natural_h = pt_to_px(height_pt.max(1.0), zoom);
    let max_w = max_width_px.max(32.0);
    if natural_w > max_w {
        let scale = max_w / natural_w;
        (max_w, (natural_h * scale).max(1.0))
    } else {
        (natural_w, natural_h)
    }
}

pub(super) fn measure_block_editor_height(source: &str, width_px: f32, zoom: f32) -> f32 {
    let inner_w = (width_px - pt_to_px(20.0, zoom)).max(60.0);
    let chars_per_line = (inner_w / pt_to_px(6.1, zoom)).floor().max(18.0) as usize;
    let lines = source
        .split('\n')
        .map(|line| line.chars().count().max(1).div_ceil(chars_per_line))
        .sum::<usize>()
        .clamp(1, 10) as f32;
    pt_to_px(BLOCK_EDITOR_VERT_PAD_PT, zoom) + lines * pt_to_px(BLOCK_EDITOR_LINE_HEIGHT_PT, zoom)
}

pub(super) fn measure_block_preview_height(
    runtime: &EquationRuntimeState,
    block_id: BlockId,
    data: &EquationBlockData,
    max_width_px: f32,
    zoom: f32,
    edit_mode: bool,
) -> f32 {
    let pad_x = pt_to_px(BLOCK_PAD_X_PT, zoom);
    let pad_y = pt_to_px(BLOCK_PAD_Y_PT, zoom);
    let numbering_gutter = if data
        .numbering
        .as_deref()
        .is_some_and(|tag| !tag.trim().is_empty())
    {
        pt_to_px(BLOCK_NUMBERING_GUTTER_PT, zoom)
    } else {
        0.0
    };
    let available_w = (max_width_px - 2.0 * pad_x - 2.0 * numbering_gutter).max(48.0);
    let font_size_pt = runtime.block_font_size_pt(data);
    let source_hash = hash_equation_source(&data.source);
    let metrics_key = MetricsKey::new(source_hash, EquationDisplayMode::Display, font_size_pt);

    let formula_h = if let Some(&(width_pt, height_pt, _)) =
        runtime.metrics_cache.peek(&metrics_key)
    {
        fit_display_equation(width_pt, height_pt, available_w, zoom).1
    } else if let Some(last_valid) = runtime.last_valid_block.peek(&block_id) {
        let base_h =
            fit_display_equation(last_valid.width_pt, last_valid.height_pt, available_w, zoom).1;
        if edit_mode {
            base_h + pt_to_px(16.0, zoom)
        } else {
            base_h
        }
    } else if let Some(options_hash) = runtime.block_options_hash.get(&block_id).copied()
        && matches!(
            runtime.peek_compiled(CompileKey {
                source_hash,
                options_hash
            }),
            Some(CompiledEquation::Error(_))
        )
    {
        pt_to_px(BLOCK_ERROR_HEIGHT_PT, zoom)
    } else {
        pt_to_px(BLOCK_PLACEHOLDER_HEIGHT_PT, zoom)
    };

    2.0 * pad_y + formula_h.max(pt_to_px(24.0, zoom))
}

pub(super) struct EquationBlockRenderer {
    pub(super) state: Rc<RefCell<EquationRuntimeState>>,
}

impl EquationBlockRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_visual(
        &self,
        block_id: BlockId,
        source: &str,
        options: EquationRenderOptions,
        metrics_key: MetricsKey,
        compile_key: CompileKey,
        max_formula_w: f32,
        zoom: f32,
        scale_factor: f32,
        preserve_last_valid_on_error: bool,
        cx: &mut App,
    ) -> EquationVisual {
        let mut runtime = self.state.borrow_mut();

        let (compiled_parsed, display_width, display_height) =
            match runtime.lookup_compiled(compile_key) {
                Some(CompiledEquation::Error(error)) => {
                    let error = error.clone();
                    if preserve_last_valid_on_error
                        && let Some(last_valid) = runtime.last_valid_block.get(&block_id).cloned()
                    {
                        let (width, height) = fit_display_equation(
                            last_valid.width_pt,
                            last_valid.height_pt,
                            max_formula_w,
                            zoom,
                        );
                        return EquationVisual::Image {
                            image: last_valid.image,
                            display_width: width,
                            display_height: height,
                            inline_error: Some(error),
                        };
                    }
                    return EquationVisual::Error(error);
                }
                Some(CompiledEquation::Ready {
                    width_pt,
                    height_pt,
                    depth_pt,
                    parsed_svg,
                }) => {
                    let (width, height) =
                        fit_display_equation(*width_pt, *height_pt, max_formula_w, zoom);
                    (
                        Some((Arc::clone(parsed_svg), *width_pt, *height_pt, *depth_pt)),
                        width,
                        height,
                    )
                }
                None => (
                    None,
                    max_formula_w.min(pt_to_px(180.0, zoom)),
                    pt_to_px(BLOCK_PLACEHOLDER_HEIGHT_PT, zoom),
                ),
            };

        let target_width_dev = quantize_device_px(display_width * scale_factor);
        let target_height_dev = ((display_height * scale_factor).round() as u32).max(1);
        let raster_key = RasterKey {
            source_hash: compile_key.source_hash,
            options_hash: compile_key.options_hash,
            target_width_dev,
            target_height_dev,
        };

        if let Some(image) = runtime.lookup_raster(raster_key) {
            if let Some((_, width_pt, height_pt, depth_pt)) = compiled_parsed {
                runtime.last_valid_block.insert(
                    block_id,
                    LastValidEquation {
                        image: Arc::clone(&image),
                        width_pt,
                        height_pt,
                        depth_pt,
                    },
                );
            }
            return EquationVisual::Image {
                image,
                display_width,
                display_height,
                inline_error: None,
            };
        }

        let stale_same_source =
            runtime.stale_raster_for(compile_key.source_hash, compile_key.options_hash);
        let last_valid_fallback = runtime.last_valid_block.get(&block_id).cloned();

        let target = InFlightTarget::Block(block_id);
        let already_in_flight = runtime
            .in_flight
            .get(&target)
            .is_some_and(|(active_key, _)| *active_key == raster_key);
        if !already_in_flight {
            let backend = Arc::clone(&runtime.backend);
            let svg_renderer = runtime.svg_renderer.clone();
            let owned_source = source.to_owned();
            let state_weak = Rc::downgrade(&self.state);
            let parent_view = runtime.parent_view.clone();
            let debounce = if preserve_last_valid_on_error
                && compiled_parsed.is_none()
                && last_valid_fallback.is_some()
            {
                Some(LIVE_COMPILE_DEBOUNCE)
            } else {
                None
            };

            let task = cx.spawn(async move |async_app: &mut AsyncApp| {
                if let Some(delay) = debounce {
                    async_app.background_executor().timer(delay).await;
                }
                let outcome = async_app
                    .background_executor()
                    .spawn(async move {
                        run_background_compile_and_raster(
                            compiled_parsed,
                            owned_source,
                            options,
                            metrics_key,
                            compile_key,
                            Some(max_formula_w),
                            zoom,
                            scale_factor,
                            backend,
                            svg_renderer,
                        )
                    })
                    .await;

                async_app.update(|cx| {
                    let Some(state_rc) = state_weak.upgrade() else {
                        return;
                    };
                    let needs_relayout = {
                        let mut runtime = state_rc.borrow_mut();
                        runtime.in_flight.remove(&target);
                        match outcome {
                            BackgroundRenderOutcome::Ready {
                                metrics_key,
                                compile_key,
                                raster_key,
                                width_pt,
                                height_pt,
                                depth_pt,
                                parsed_svg,
                                image,
                            } => {
                                let prev_metrics = runtime.metrics_cache.get(&metrics_key).copied();
                                runtime
                                    .insert_metrics(metrics_key, (width_pt, height_pt, depth_pt));
                                runtime.last_valid_block.insert(
                                    block_id,
                                    LastValidEquation {
                                        image: Arc::clone(&image),
                                        width_pt,
                                        height_pt,
                                        depth_pt,
                                    },
                                );
                                runtime.insert_compiled(
                                    compile_key,
                                    CompiledEquation::Ready {
                                        width_pt,
                                        height_pt,
                                        depth_pt,
                                        parsed_svg,
                                    },
                                );
                                runtime.insert_raster(raster_key, image);
                                prev_metrics != Some((width_pt, height_pt, depth_pt))
                            }
                            BackgroundRenderOutcome::Error { compile_key, error } => {
                                runtime
                                    .insert_compiled(compile_key, CompiledEquation::Error(error));
                                true
                            }
                        }
                    };

                    if let Some(view) = parent_view.upgrade() {
                        view.update(cx, |view, cx| {
                            if needs_relayout {
                                view.invalidate_block_layout(block_id, cx);
                            } else {
                                cx.notify();
                            }
                        });
                    }
                });
            });

            runtime.in_flight.insert(target, (raster_key, task));
        }

        if let Some(image) = stale_same_source {
            return EquationVisual::Image {
                image,
                display_width,
                display_height,
                inline_error: None,
            };
        }

        if let Some(last_valid) = last_valid_fallback {
            let (width, height) = fit_display_equation(
                last_valid.width_pt,
                last_valid.height_pt,
                max_formula_w,
                zoom,
            );
            return EquationVisual::Image {
                image: last_valid.image,
                display_width: width,
                display_height: height,
                inline_error: None,
            };
        }

        EquationVisual::Loading
    }
}
