use super::*;
use gpui_kit::StatefulInteractiveElement;

impl BlockRenderer for EquationBlockRenderer {
    type Spec = EquationBlockSpec;

    fn measure_leaf(
        &self,
        context: crate::gpui::extension::BlockLeafMeasureContext<'_, EquationBlockData>,
        _window: &Window,
    ) -> Size {
        let block_id = context.block_id();
        let data = context.data();
        let max_width = context.max_width();
        let zoom = context.zoom();
        let runtime = self.state.borrow();
        let width = max_width.max(120.0);
        let mode = runtime.view_mode(block_id);
        let preview_h = measure_block_preview_height(
            &runtime,
            block_id,
            data,
            width,
            zoom,
            mode == EquationViewMode::Edit,
        );
        let total_height = match mode {
            EquationViewMode::Rendered => preview_h,
            EquationViewMode::Edit => {
                let header_h = pt_to_px(BLOCK_HEADER_HEIGHT_PT, zoom);
                let editor_h = measure_block_editor_height(&data.source, width, zoom);
                header_h + preview_h + editor_h + 1.0
            }
        };
        Size::new(width, total_height.max(pt_to_px(32.0, zoom)))
    }

    fn render(
        &self,
        context: BlockRenderContext<'_, EquationBlockData>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        let block_id = context.block_id;
        let zoom = context.zoom;
        let theme = context.theme;
        let eq_theme = EquationTheme::resolve(theme);
        let ink_color = hsla_to_rgba(eq_theme.ink_color);
        let font_size_pt = self.state.borrow().block_font_size_pt(context.data);
        let options = EquationRenderOptions::display(font_size_pt, ink_color);
        let options_hash = options.fingerprint();
        let source_hash = hash_equation_source(&context.data.source);
        let metrics_key = MetricsKey::new(source_hash, EquationDisplayMode::Display, font_size_pt);
        let compile_key = CompileKey {
            source_hash,
            options_hash,
        };

        let (policy, parent_view, mode, copied, hovered, pinned) = {
            let mut runtime = self.state.borrow_mut();
            runtime.block_options_hash.insert(block_id, options_hash);
            let parent = runtime.parent_view.clone();
            let (policy, pinned) = parent
                .upgrade()
                .map(|view| {
                    let view = view.read(cx);
                    (view.policy(), view.is_block_menu_pinned(block_id))
                })
                .unwrap_or_else(|| (InteractionPolicy::viewer(), false));
            let mode = runtime.view_mode(block_id);
            let copied = runtime.copied_block == Some(block_id);
            let hovered = runtime.hovered_block == Some(block_id);
            (policy, parent, mode, copied, hovered, pinned)
        };

        let total_w: f32 = context.bounds.size.width.into();
        let pad_x = pt_to_px(BLOCK_PAD_X_PT, zoom);
        let pad_y = pt_to_px(BLOCK_PAD_Y_PT, zoom);
        let numbering_tag = context
            .data
            .numbering
            .as_deref()
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(|tag| format!("({tag})"));
        let numbering_gutter = if numbering_tag.is_some() {
            pt_to_px(BLOCK_NUMBERING_GUTTER_PT, zoom)
        } else {
            0.0
        };
        let max_formula_w = (total_w - 2.0 * pad_x - 2.0 * numbering_gutter).max(48.0);
        let scale_factor = window.scale_factor().max(1.0);

        let visual = self.prepare_visual(
            block_id,
            &context.data.source,
            options,
            metrics_key,
            compile_key,
            max_formula_w,
            zoom,
            scale_factor,
            mode == EquationViewMode::Edit,
            cx,
        );

        let formula_body = build_equation_preview_element(
            visual,
            numbering_tag.as_deref(),
            zoom,
            theme,
            pad_x,
            pad_y,
        );

        if mode == EquationViewMode::Rendered {
            let can_edit = policy.editing.enabled;
            let has_menu = can_edit || policy.can_copy_code();
            let show_controls = has_menu && (hovered || copied || pinned);
            let hover_state = Rc::clone(&self.state);
            let hover_parent = parent_view.clone();
            let click_parent = parent_view.clone();
            let rendered_hover_bg = eq_theme.rendered_hover_background;
            let mut rendered_card = div()
                .id(("equation-block-card", block_id.0))
                .relative()
                .size_full()
                .rounded(px(pt_to_px(theme.ui.card_radius, zoom)))
                .flex()
                .items_center()
                .justify_center()
                .hover(move |style| style.bg(rendered_hover_bg))
                .on_hover(move |is_hovered, _window, cx| {
                    let changed = {
                        let mut runtime = hover_state.borrow_mut();
                        if *is_hovered {
                            if runtime.hovered_block != Some(block_id) {
                                runtime.hovered_block = Some(block_id);
                                true
                            } else {
                                false
                            }
                        } else if runtime.hovered_block == Some(block_id) {
                            runtime.hovered_block = None;
                            true
                        } else {
                            false
                        }
                    };
                    if changed && let Some(view) = hover_parent.upgrade() {
                        view.update(cx, |_, cx| cx.notify());
                    }
                })
                .child(formula_body);

            if pinned {
                rendered_card = rendered_card.bg(rendered_hover_bg);
            }

            if show_controls {
                rendered_card = rendered_card.child(build_rendered_hover_menu(
                    block_id,
                    &context.data.source,
                    copied,
                    policy,
                    zoom,
                    theme,
                    Rc::clone(&self.state),
                    parent_view,
                ));
            }

            if has_menu {
                rendered_card = rendered_card.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    move |event, window, cx| {
                        if let Some(view) = click_parent.upgrade() {
                            view.update(cx, |view, cx| {
                                if can_edit && event.click_count >= 2 {
                                    view.activate_hosted_block_menu(block_id, false, window, cx);
                                    view.dispatch_extension_command(
                                        SetEquationViewMode {
                                            block_id,
                                            mode: EquationViewMode::Edit,
                                        },
                                        cx,
                                    );
                                } else {
                                    view.activate_hosted_block_menu(block_id, true, window, cx);
                                }
                            });
                        }
                        cx.stop_propagation();
                    },
                );
            }

            return Some(CustomRenderOutput::Element(
                rendered_card.into_any_element(),
            ));
        }

        let (editor_entity, newly_created) = {
            let mut runtime = self.state.borrow_mut();
            if let Some(existing) = runtime.block_editors.get(&block_id).cloned() {
                (existing, false)
            } else {
                let initial_source = context.data.source.clone();
                let initial_theme = theme.clone();
                let editable = policy.editing.enabled;
                let parent_for_editor = parent_view.clone();
                let entity = cx.new(|cx| {
                    EquationBlockSourceEditor::new(
                        block_id,
                        &initial_source,
                        &initial_theme,
                        editable,
                        zoom,
                        parent_for_editor,
                        cx,
                    )
                });
                runtime.block_editors.insert(block_id, entity.clone());
                (entity, true)
            }
        };
        editor_entity.update(cx, |editor, cx| {
            editor.sync(
                &context.data.source,
                theme,
                policy.editing.enabled,
                zoom,
                cx,
            );
            if newly_created && policy.editing.enabled {
                editor.focus_editor(window, cx);
            }
        });

        let header = build_block_edit_header(
            block_id,
            &context.data.source,
            copied,
            policy.editing.enabled,
            zoom,
            theme,
            Rc::clone(&self.state),
            parent_view.clone(),
        );
        let editor_h = measure_block_editor_height(&context.data.source, total_w, zoom);
        let edit_card_parent = parent_view;

        let edit_card = div()
            .id(("equation-block-edit-card", block_id.0))
            .size_full()
            .overflow_hidden()
            .font_family(theme.ui.font_family.clone())
            .flex()
            .flex_col()
            .rounded(px(pt_to_px(theme.ui.card_radius, zoom)))
            .border_1()
            .border_color(eq_theme.card_border)
            .bg(eq_theme.card_background)
            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                if let Some(view) = edit_card_parent.upgrade() {
                    view.update(cx, |view, cx| {
                        view.activate_hosted_block_menu(block_id, false, window, cx);
                    });
                }
                cx.stop_propagation();
            })
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .bg(eq_theme.preview_background)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(formula_body),
            )
            .child(
                div()
                    .w_full()
                    .h(px(editor_h))
                    .flex_none()
                    .border_t_1()
                    .border_color(theme.ui.separator)
                    .overflow_hidden()
                    .child(editor_entity),
            )
            .into_any_element();

        Some(CustomRenderOutput::Element(edit_card))
    }

    fn plain_text(&self, data: &EquationBlockData) -> Option<String> {
        Some(format!("$$\n{}\n$$", data.source))
    }

    fn html(&self, data: &EquationBlockData) -> Option<String> {
        let escaped = escape_html(&data.source);
        Some(format!(
            "<div class=\"math-display\" data-latex=\"{escaped}\">$${escaped}$$</div>"
        ))
    }
}

pub(super) struct InlineEquationRenderer {
    pub(super) state: Rc<RefCell<EquationRuntimeState>>,
}

impl InlineEquationRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_inline_visual(
        &self,
        block_id: BlockId,
        object_id: InlineObjectId,
        source: &str,
        options: EquationRenderOptions,
        metrics_key: MetricsKey,
        compile_key: CompileKey,
        zoom: f32,
        scale_factor: f32,
        cx: &mut App,
    ) -> EquationVisual {
        let mut runtime = self.state.borrow_mut();

        let (compiled_parsed, display_width, display_height, clear_error) =
            match runtime.lookup_compiled(compile_key) {
                Some(CompiledEquation::Error(error)) => {
                    let error = error.clone();
                    runtime
                        .inline_last_error
                        .insert((block_id, object_id), error.to_string());
                    if let Some(last_valid) = runtime
                        .last_valid_inline
                        .get(&(block_id, object_id))
                        .cloned()
                    {
                        return EquationVisual::Image {
                            image: last_valid.image,
                            display_width: pt_to_px(last_valid.width_pt, zoom),
                            display_height: pt_to_px(last_valid.height_pt, zoom),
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
                }) => (
                    Some((Arc::clone(parsed_svg), *width_pt, *height_pt, *depth_pt)),
                    pt_to_px(*width_pt, zoom),
                    pt_to_px(*height_pt, zoom),
                    true,
                ),
                None => (
                    None,
                    estimate_inline_width_px(source, options.font_size_pt, zoom),
                    pt_to_px(options.font_size_pt * 1.15, zoom),
                    false,
                ),
            };
        if clear_error {
            runtime.inline_last_error.remove(&(block_id, object_id));
        }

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
                runtime.last_valid_inline.insert(
                    (block_id, object_id),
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
        let last_valid_fallback = runtime
            .last_valid_inline
            .get(&(block_id, object_id))
            .cloned();

        let target = InFlightTarget::Inline(block_id, object_id);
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
            let is_editing_this = runtime
                .active_inline_editor
                .as_ref()
                .is_some_and(|active| active.block_id == block_id && active.object_id == object_id);
            let debounce =
                if is_editing_this && compiled_parsed.is_none() && last_valid_fallback.is_some() {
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
                            None,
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
                                runtime.inline_last_error.remove(&(block_id, object_id));
                                runtime
                                    .insert_metrics(metrics_key, (width_pt, height_pt, depth_pt));
                                runtime.last_valid_inline.insert(
                                    (block_id, object_id),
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
                                    .inline_last_error
                                    .insert((block_id, object_id), error.to_string());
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
            return EquationVisual::Image {
                image: last_valid.image,
                display_width: pt_to_px(last_valid.width_pt, zoom),
                display_height: pt_to_px(last_valid.height_pt, zoom),
                inline_error: None,
            };
        }

        EquationVisual::Loading
    }
}

pub(super) fn estimate_inline_width_px(source: &str, font_size_pt: f32, zoom: f32) -> f32 {
    let char_count = source.trim().chars().count().clamp(2, 24) as f32;
    pt_to_px(char_count * font_size_pt * 0.52, zoom)
}
