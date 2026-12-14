use super::*;

impl<S> MermaidBlockRenderer<S> {
    pub(super) fn new(state: Rc<RefCell<MermaidRuntimeState>>) -> Self {
        Self {
            state,
            spec: PhantomData,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_diagram_visual(
        &self,
        block_id: BlockId,
        source: &str,
        palette: MermaidThemePalette,
        compile_key: CompileKey,
        max_body_w: f32,
        max_body_h: f32,
        zoom: f32,
        scale_factor: f32,
        live_split_mode: bool,
        cx: &mut App,
    ) -> DiagramVisual {
        let mut runtime = self.state.borrow_mut();

        let (compiled_parsed, display_width, display_height, view_box, labels) =
            match runtime.lookup_compiled(compile_key) {
                Some(CompiledDiagram::Error(error)) => {
                    let error = error.clone();
                    if live_split_mode
                        && let Some(last_valid) = runtime.last_valid_diagram.get(&block_id).cloned()
                    {
                        let (w, h) = fit_diagram_size(
                            last_valid.intrinsic_width,
                            last_valid.intrinsic_height,
                            max_body_w,
                            max_body_h,
                            zoom,
                        );
                        return DiagramVisual::Image {
                            image: last_valid.image,
                            display_width: w,
                            display_height: h,
                            view_box: last_valid.view_box,
                            labels: last_valid.labels,
                            inline_error: Some(error),
                        };
                    }
                    return DiagramVisual::Error(error);
                }
                Some(CompiledDiagram::Ready {
                    intrinsic_width,
                    intrinsic_height,
                    view_box,
                    labels,
                    parsed_svg,
                }) => {
                    let (w, h) = fit_diagram_size(
                        *intrinsic_width,
                        *intrinsic_height,
                        max_body_w,
                        max_body_h,
                        zoom,
                    );
                    (
                        Some((
                            Arc::clone(parsed_svg),
                            *intrinsic_width,
                            *intrinsic_height,
                            *view_box,
                            labels.clone(),
                        )),
                        w,
                        h,
                        Some(*view_box),
                        Some(labels.clone()),
                    )
                }
                None => (
                    None,
                    max_body_w,
                    pt_to_px(PLACEHOLDER_BODY_HEIGHT_PT, zoom),
                    None,
                    None,
                ),
            };

        let target_width_dev = quantize_device_px(display_width * scale_factor);
        let target_height_dev = ((target_width_dev as f32)
            * (display_height / display_width.max(1.0)))
        .round()
        .clamp(16.0, 8192.0) as u32;
        let raster_key = RasterKey {
            source_hash: compile_key.source_hash,
            theme_hash: compile_key.theme_hash,
            target_width_dev,
            target_height_dev,
        };

        if let Some(image) = runtime.lookup_raster(raster_key) {
            let resolved_view_box = view_box
                .unwrap_or_else(|| SvgViewBox::new(0.0, 0.0, display_width, display_height));
            let resolved_labels = labels.unwrap_or_default();
            if let Some((_, intrinsic_width, intrinsic_height, vb, lbls)) = compiled_parsed {
                runtime.last_valid_diagram.insert(
                    block_id,
                    LastValidDiagram {
                        image: Arc::clone(&image),
                        intrinsic_width,
                        intrinsic_height,
                        view_box: vb,
                        labels: lbls,
                    },
                );
            }
            return DiagramVisual::Image {
                image,
                display_width,
                display_height,
                view_box: resolved_view_box,
                labels: resolved_labels,
                inline_error: None,
            };
        }

        // Keep the most recent RenderImage visible during zoom, resize, or live typing while the
        // updated diagram compiles and rasterizes asynchronously.
        let stale_same_source =
            runtime.stale_raster_for(compile_key.source_hash, compile_key.theme_hash);
        let last_valid_fallback = runtime.last_valid_diagram.get(&block_id).cloned();

        let already_in_flight = runtime
            .in_flight
            .get(&block_id)
            .is_some_and(|(active_key, _)| *active_key == raster_key);
        if !already_in_flight {
            let backend = Arc::clone(&runtime.backend);
            let svg_renderer = runtime.svg_renderer.clone();
            let owned_source = source.to_owned();
            let state_weak = Rc::downgrade(&self.state);
            let parent_view = runtime.parent_view.clone();
            let debounce =
                if live_split_mode && compiled_parsed.is_none() && last_valid_fallback.is_some() {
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
                            palette,
                            compile_key,
                            raster_key,
                            max_body_w,
                            max_body_h,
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
                        runtime.in_flight.remove(&block_id);
                        match outcome {
                            BackgroundRenderOutcome::Ready {
                                compile_key,
                                raster_key,
                                intrinsic_width,
                                intrinsic_height,
                                view_box,
                                labels,
                                parsed_svg,
                                image,
                            } => {
                                let was_compiled = runtime.peek_compiled(compile_key).is_some();
                                runtime.last_valid_diagram.insert(
                                    block_id,
                                    LastValidDiagram {
                                        image: Arc::clone(&image),
                                        intrinsic_width,
                                        intrinsic_height,
                                        view_box,
                                        labels: labels.clone(),
                                    },
                                );
                                runtime.insert_dimension(
                                    compile_key.source_hash,
                                    PremeasuredDiagram::Ready {
                                        intrinsic_width,
                                        intrinsic_height,
                                    },
                                );
                                runtime.insert_compiled(
                                    compile_key,
                                    CompiledDiagram::Ready {
                                        intrinsic_width,
                                        intrinsic_height,
                                        view_box,
                                        labels,
                                        parsed_svg,
                                    },
                                );
                                runtime.insert_raster(raster_key, image);
                                !was_compiled
                            }
                            BackgroundRenderOutcome::Error { compile_key, error } => {
                                runtime.insert_dimension(
                                    compile_key.source_hash,
                                    PremeasuredDiagram::Error,
                                );
                                runtime.insert_compiled(compile_key, CompiledDiagram::Error(error));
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

            runtime.in_flight.insert(block_id, (raster_key, task));
        }

        if let Some(image) = stale_same_source {
            return DiagramVisual::Image {
                image,
                display_width,
                display_height,
                view_box: view_box
                    .unwrap_or_else(|| SvgViewBox::new(0.0, 0.0, display_width, display_height)),
                labels: labels.unwrap_or_default(),
                inline_error: None,
            };
        }

        if let Some(last_valid) = last_valid_fallback {
            let (w, h) = fit_diagram_size(
                last_valid.intrinsic_width,
                last_valid.intrinsic_height,
                max_body_w,
                max_body_h,
                zoom,
            );
            return DiagramVisual::Image {
                image: last_valid.image,
                display_width: w,
                display_height: h,
                view_box: last_valid.view_box,
                labels: last_valid.labels,
                inline_error: None,
            };
        }

        DiagramVisual::Loading
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn run_background_compile_and_raster(
    existing_parsed: Option<(Arc<ParsedSvg>, f32, f32, SvgViewBox, Vec<MermaidSvgLabel>)>,
    source: String,
    palette: MermaidThemePalette,
    compile_key: CompileKey,
    initial_raster_key: RasterKey,
    max_body_w: f32,
    max_body_h: f32,
    zoom: f32,
    scale_factor: f32,
    backend: Arc<dyn MermaidBackend>,
    svg_renderer: SvgRenderer,
) -> BackgroundRenderOutcome {
    let (parsed_svg, intrinsic_width, intrinsic_height, view_box, labels) = match existing_parsed {
        Some(existing) => existing,
        None => {
            let svg = match backend.render_svg(&source, &palette) {
                Ok(svg) => svg,
                Err(error) => {
                    return BackgroundRenderOutcome::Error { compile_key, error };
                }
            };
            let (view_box, labels) =
                extract_svg_labels(&svg.svg, svg.intrinsic_width, svg.intrinsic_height);
            let parsed = match svg_renderer.parse_svg(svg.svg.as_bytes()) {
                Ok(parsed) => Arc::new(parsed),
                Err(error) => {
                    return BackgroundRenderOutcome::Error {
                        compile_key,
                        error: MermaidRenderError::new(format!(
                            "Failed to parse compiled Mermaid SVG: {error}"
                        )),
                    };
                }
            };
            (
                parsed,
                svg.intrinsic_width,
                svg.intrinsic_height,
                view_box,
                labels,
            )
        }
    };

    let (fitted_w, fitted_h) = fit_diagram_size(
        intrinsic_width,
        intrinsic_height,
        max_body_w,
        max_body_h,
        zoom,
    );
    let target_width_dev = quantize_device_px(fitted_w * scale_factor);
    let target_height_dev = ((target_width_dev as f32) * (fitted_h / fitted_w.max(1.0)))
        .round()
        .clamp(16.0, 8192.0) as u32;
    let raster_key = RasterKey {
        source_hash: initial_raster_key.source_hash,
        theme_hash: initial_raster_key.theme_hash,
        target_width_dev,
        target_height_dev,
    };

    let device_size = GpuiSize {
        width: DevicePixels(target_width_dev.min(i32::MAX as u32) as i32),
        height: DevicePixels(target_height_dev.min(i32::MAX as u32) as i32),
    };
    match svg_renderer.render_parsed(&parsed_svg, SvgSize::ExactSize(device_size)) {
        Ok(image) => BackgroundRenderOutcome::Ready {
            compile_key,
            raster_key,
            intrinsic_width,
            intrinsic_height,
            view_box,
            labels,
            parsed_svg,
            image,
        },
        Err(error) => BackgroundRenderOutcome::Error {
            compile_key,
            error: MermaidRenderError::new(format!("Failed to rasterize Mermaid SVG: {error}")),
        },
    }
}

const MAX_OVERLAY_RASTER_EDGE: f32 = 4096.0;
const MAX_OVERLAY_RASTER_PIXELS: f32 = 16_777_216.0;

fn capped_overlay_raster_size(
    display_width: f32,
    display_height: f32,
    scale_factor: f32,
) -> (u32, u32) {
    let raw_w = (display_width * scale_factor).max(16.0);
    let raw_h = (display_height * scale_factor).max(16.0);
    let edge_scale = (MAX_OVERLAY_RASTER_EDGE / raw_w.max(raw_h)).min(1.0);
    let mut scaled_w = raw_w * edge_scale;
    let mut scaled_h = raw_h * edge_scale;
    let area = scaled_w * scaled_h;
    if area > MAX_OVERLAY_RASTER_PIXELS {
        let area_scale = (MAX_OVERLAY_RASTER_PIXELS / area).sqrt();
        scaled_w *= area_scale;
        scaled_h *= area_scale;
    }
    let target_w = quantize_device_px(scaled_w).min(MAX_OVERLAY_RASTER_EDGE as u32);
    let target_h = ((target_w as f32) * (scaled_h / scaled_w.max(1.0)))
        .round()
        .clamp(16.0, MAX_OVERLAY_RASTER_EDGE) as u32;
    (target_w, target_h)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_overlay_diagram_image(
    state: &Rc<RefCell<MermaidRuntimeState>>,
    block_id: BlockId,
    source: &str,
    palette: MermaidThemePalette,
    display_width: f32,
    display_height: f32,
    scale_factor: f32,
    cx: &mut App,
) -> ((f32, f32), Option<Arc<RenderImage>>) {
    let source_hash = hash_mermaid_source(source);
    let theme_hash = palette.fingerprint();
    let compile_key = CompileKey {
        source_hash,
        theme_hash,
    };
    let mut runtime = state.borrow_mut();

    let (intrinsic_size, compiled_parsed) = match runtime.lookup_compiled(compile_key) {
        Some(CompiledDiagram::Ready {
            intrinsic_width,
            intrinsic_height,
            view_box,
            labels,
            parsed_svg,
        }) => (
            (*intrinsic_width, *intrinsic_height),
            Some((
                Arc::clone(parsed_svg),
                *intrinsic_width,
                *intrinsic_height,
                *view_box,
                labels.clone(),
            )),
        ),
        _ => {
            if let Some(last_valid) = runtime.last_valid_diagram.get(&block_id) {
                (
                    (last_valid.intrinsic_width, last_valid.intrinsic_height),
                    None,
                )
            } else {
                return ((display_width.max(16.0), display_height.max(16.0)), None);
            }
        }
    };

    let (target_width_dev, target_height_dev) =
        capped_overlay_raster_size(display_width, display_height, scale_factor);
    let raster_key = RasterKey {
        source_hash,
        theme_hash,
        target_width_dev,
        target_height_dev,
    };

    if let Some(image) = runtime.lookup_raster(raster_key) {
        return (intrinsic_size, Some(image));
    }

    let stale = runtime
        .stale_raster_for(source_hash, theme_hash)
        .or_else(|| {
            runtime
                .last_valid_diagram
                .get(&block_id)
                .map(|last| Arc::clone(&last.image))
        });

    let already_in_flight = runtime
        .in_flight
        .get(&block_id)
        .is_some_and(|(active_key, _)| *active_key == raster_key);
    if !already_in_flight
        && let Some((parsed_svg, intrinsic_w, intrinsic_h, view_box, labels)) = compiled_parsed
    {
        let svg_renderer = runtime.svg_renderer.clone();
        let state_weak = Rc::downgrade(state);
        let parent_view = runtime.parent_view.clone();
        let task = cx.spawn(async move |async_app: &mut AsyncApp| {
            let outcome = async_app
                .background_executor()
                .spawn(async move {
                    let device_size = GpuiSize {
                        width: DevicePixels(target_width_dev.min(i32::MAX as u32) as i32),
                        height: DevicePixels(target_height_dev.min(i32::MAX as u32) as i32),
                    };
                    match svg_renderer.render_parsed(&parsed_svg, SvgSize::ExactSize(device_size)) {
                        Ok(image) => BackgroundRenderOutcome::Ready {
                            compile_key,
                            raster_key,
                            intrinsic_width: intrinsic_w,
                            intrinsic_height: intrinsic_h,
                            view_box,
                            labels,
                            parsed_svg,
                            image,
                        },
                        Err(error) => BackgroundRenderOutcome::Error {
                            compile_key,
                            error: MermaidRenderError::new(format!(
                                "Failed to rasterize Mermaid SVG: {error}"
                            )),
                        },
                    }
                })
                .await;
            async_app.update(|cx| {
                if let Some(state_rc) = state_weak.upgrade() {
                    let mut runtime = state_rc.borrow_mut();
                    runtime.in_flight.remove(&block_id);
                    if let BackgroundRenderOutcome::Ready {
                        raster_key, image, ..
                    } = outcome
                    {
                        runtime.insert_raster(raster_key, image);
                    }
                }
                if let Some(view) = parent_view.upgrade() {
                    view.update(cx, |_, cx| cx.notify());
                }
            });
        });
        runtime.in_flight.insert(block_id, (raster_key, task));
    }

    (intrinsic_size, stale)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn style_header_button(
    id: (&'static str, u64),
    zoom: f32,
    radius_pt: f32,
    background: Hsla,
    hover_background: Hsla,
    border: Hsla,
    foreground: Hsla,
    selected: bool,
) -> gpui_kit::base::Button {
    gpui_kit::base::Button::new(id)
        .focusable(false)
        .selected(selected)
        .h(px(pt_to_px(CARD_HEADER_CONTROL_HEIGHT_PT, zoom)))
        .px(px(pt_to_px(6.5, zoom)))
        .rounded(px(pt_to_px(radius_pt, zoom)))
        .border_1()
        .border_color(border)
        .bg(background)
        .text_size(px(pt_to_px(8.0, zoom)))
        .text_color(foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_background))
}
