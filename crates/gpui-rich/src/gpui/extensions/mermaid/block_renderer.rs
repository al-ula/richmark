use super::header::MermaidZoomTarget;
use super::*;
use gpui_kit::StatefulInteractiveElement;

impl<S: BlockSpec<Shape = block_shape::Leaf, Data = MermaidData>> BlockRenderer
    for MermaidBlockRenderer<S>
{
    type Spec = S;

    fn measure_leaf(
        &self,
        context: crate::gpui::extension::BlockLeafMeasureContext<'_, MermaidData>,
        _window: &Window,
    ) -> Size {
        let block_id = context.block_id();
        let data = context.data();
        let max_width = context.max_width();
        let zoom = context.zoom();
        let mut runtime = self.state.borrow_mut();
        let width = max_width.max(120.0);
        let header_h = pt_to_px(CARD_HEADER_HEIGHT_PT, zoom);

        let body_height = match runtime.view_mode(block_id) {
            MermaidViewMode::Source => measure_source_body_height(&data.source, width, zoom),
            MermaidViewMode::Diagram => {
                measure_diagram_body_height(&runtime, block_id, data, width, zoom, false)
            }
            MermaidViewMode::Split => {
                let side_by_side = width >= pt_to_px(SPLIT_MIN_SIDE_BY_SIDE_WIDTH_PT, zoom);
                if side_by_side {
                    let divider_w = pt_to_px(SPLIT_DIVIDER_HIT_PT, zoom);
                    let ratio = runtime.split_ratio(block_id);
                    let left_w = ((width - divider_w) * ratio).max(100.0);
                    let right_w = (width - divider_w - left_w).max(100.0);
                    let source_h = measure_source_body_height(&data.source, left_w, zoom);
                    let diagram_h =
                        measure_diagram_body_height(&runtime, block_id, data, right_w, zoom, true);
                    source_h
                        .max(diagram_h)
                        .max(pt_to_px(SPLIT_MIN_BODY_HEIGHT_PT, zoom))
                } else {
                    let source_h = measure_source_body_height(&data.source, width, zoom);
                    let diagram_h =
                        measure_diagram_body_height(&runtime, block_id, data, width, zoom, true);
                    source_h + diagram_h + 1.0
                }
            }
        };

        let height = header_h + body_height;
        runtime.block_measured_height.insert(block_id, height);
        Size::new(
            width,
            height.max(pt_to_px(CARD_HEADER_HEIGHT_PT + 32.0, zoom)),
        )
    }

    fn render(
        &self,
        context: BlockRenderContext<'_, MermaidData>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        let block_id = context.block_id;
        let is_flowchart = S::KIND == FlowchartSpec::KIND;
        let label = if is_flowchart {
            "Flowchart.js"
        } else {
            "Mermaid"
        };
        let zoom = context.zoom;
        let theme = context.theme;
        let palette = palette_from_rich_theme(theme);
        let theme_hash = palette.fingerprint();
        let source_hash = hash_mermaid_source(&context.data.source);
        let compile_key = CompileKey {
            source_hash,
            theme_hash,
        };

        let (policy, parent_view, mode, copied, hovered, split_ratio) = {
            let mut runtime = self.state.borrow_mut();
            runtime.block_theme_hash.insert(block_id, theme_hash);
            let parent = runtime.parent_view.clone();
            let policy = parent
                .upgrade()
                .map(|view| view.read(cx).policy())
                .unwrap_or_else(InteractionPolicy::viewer);
            let mode = runtime.view_mode(block_id);
            let copied = runtime.copied_block == Some(block_id);
            let hovered = runtime.hovered_block == Some(block_id);
            let split_ratio = runtime.split_ratio(block_id);
            (policy, parent, mode, copied, hovered, split_ratio)
        };

        let needs_source_editor = matches!(mode, MermaidViewMode::Source | MermaidViewMode::Split);
        let editor_entity = if needs_source_editor {
            let (entity, newly_created) = {
                let mut runtime = self.state.borrow_mut();
                if let Some(existing) = runtime.draft_editors.get(&block_id).cloned() {
                    (existing, false)
                } else {
                    let initial_source = context.data.source.clone();
                    let initial_theme = theme.clone();
                    let editable = policy.editing.enabled;
                    let parent_for_editor = parent_view.clone();
                    let entity = cx.new(|cx| {
                        MermaidSourceEditor::new(
                            block_id,
                            &initial_source,
                            &initial_theme,
                            editable,
                            zoom,
                            parent_for_editor,
                            cx,
                        )
                    });
                    runtime.draft_editors.insert(block_id, entity.clone());
                    (entity, true)
                }
            };
            entity.update(cx, |editor, cx| {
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
            Some(entity)
        } else {
            None
        };

        let active_label_edit = {
            let runtime = self.state.borrow();
            runtime
                .active_label_edit
                .as_ref()
                .filter(|edit| edit.block_id == block_id)
                .map(|edit| {
                    (
                        edit.label_text.clone(),
                        edit.occurrence,
                        edit.editor.clone(),
                    )
                })
        };
        if let Some((_, _, label_editor)) = &active_label_edit {
            label_editor.update(cx, |editor, cx| {
                editor.sync(theme, zoom, cx);
            });
        }

        let total_w: f32 = context.bounds.size.width.into();
        let scale_factor = window.scale_factor().max(1.0);
        let pad_x = pt_to_px(CARD_PAD_X_PT, zoom);
        let max_body_h = pt_to_px(
            context
                .data
                .max_height_pt
                .unwrap_or_else(|| self.state.borrow().config.default_max_height_pt)
                .max(64.0),
            zoom,
        );

        let clean_caption = context
            .data
            .caption
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let mut zoom_target: Option<MermaidZoomTarget> = None;

        let body = match mode {
            MermaidViewMode::Source => {
                let editor_entity = editor_entity.clone()?;
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .child(editor_entity)
                    .into_any_element()
            }
            MermaidViewMode::Diagram => {
                let max_body_w = (total_w - 2.0 * pad_x - 2.0).max(16.0);
                let render_visual = self.prepare_diagram_visual(
                    block_id,
                    &context.data.source,
                    palette,
                    compile_key,
                    max_body_w,
                    max_body_h,
                    zoom,
                    scale_factor,
                    false,
                    cx,
                );
                if let DiagramVisual::Image { view_box, .. } = &render_visual {
                    zoom_target = Some(MermaidZoomTarget {
                        caption: clean_caption.clone(),
                        fallback_intrinsic: (view_box.width.max(1.0), view_box.height.max(1.0)),
                    });
                }
                build_diagram_body(
                    block_id,
                    &context.data.source,
                    context.data.caption.as_deref(),
                    render_visual,
                    policy,
                    zoom,
                    theme,
                    Rc::clone(&self.state),
                    parent_view.clone(),
                    active_label_edit,
                    label,
                    !is_flowchart,
                )
            }
            MermaidViewMode::Split => {
                let editor_entity = editor_entity.clone()?;
                let side_by_side = total_w >= pt_to_px(SPLIT_MIN_SIDE_BY_SIDE_WIDTH_PT, zoom);
                let divider_w = pt_to_px(SPLIT_DIVIDER_HIT_PT, zoom);

                let (left_w, diagram_pane_w) = if side_by_side {
                    let usable_w = (total_w - divider_w).max(200.0);
                    let lw = (usable_w * split_ratio).max(100.0);
                    let rw = (usable_w - lw).max(100.0);
                    (lw, rw)
                } else {
                    (total_w, total_w)
                };

                let max_body_w = (diagram_pane_w - 2.0 * pad_x - 2.0).max(16.0);
                let render_visual = self.prepare_diagram_visual(
                    block_id,
                    &context.data.source,
                    palette,
                    compile_key,
                    max_body_w,
                    max_body_h,
                    zoom,
                    scale_factor,
                    true,
                    cx,
                );
                if let DiagramVisual::Image { view_box, .. } = &render_visual {
                    zoom_target = Some(MermaidZoomTarget {
                        caption: clean_caption.clone(),
                        fallback_intrinsic: (view_box.width.max(1.0), view_box.height.max(1.0)),
                    });
                }
                let diagram_pane = build_diagram_body(
                    block_id,
                    &context.data.source,
                    context.data.caption.as_deref(),
                    render_visual,
                    policy,
                    zoom,
                    theme,
                    Rc::clone(&self.state),
                    parent_view.clone(),
                    active_label_edit,
                    label,
                    !is_flowchart,
                );

                if side_by_side {
                    let drag_start_state = Rc::clone(&self.state);
                    let drag_move_state = Rc::clone(&self.state);
                    let drag_move_parent = parent_view.clone();
                    let drag_end_state = Rc::clone(&self.state);
                    let drag_end_out_state = Rc::clone(&self.state);
                    let reset_state = Rc::clone(&self.state);
                    let reset_parent = parent_view.clone();
                    let container_usable_w = (total_w - divider_w).max(200.0);

                    let divider_hover_bg = theme.ui.item_hover_background;
                    let divider = div()
                        .id(("mermaid-split-divider", block_id.0))
                        .w(px(divider_w))
                        .h_full()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_col_resize()
                        .hover(move |style| style.bg(divider_hover_bg))
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            if event.click_count >= 2 {
                                reset_state
                                    .borrow_mut()
                                    .set_split_ratio(block_id, DEFAULT_SPLIT_RATIO);
                                if let Some(view) = reset_parent.upgrade() {
                                    view.update(cx, |view, cx| {
                                        view.invalidate_block_layout(block_id, cx);
                                    });
                                }
                            } else {
                                let start_x: f32 = event.position.x.into();
                                let mut runtime = drag_start_state.borrow_mut();
                                let start_ratio = runtime.split_ratio(block_id);
                                runtime.split_drag = Some(SplitDragState {
                                    block_id,
                                    start_x,
                                    start_ratio,
                                    container_width: container_usable_w,
                                });
                            }
                            cx.stop_propagation();
                        })
                        .child(div().w(px(1.0)).h_full().bg(theme.ui.separator));

                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full()
                        .flex()
                        .flex_row()
                        .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
                            let drag = {
                                let runtime = drag_move_state.borrow();
                                runtime
                                    .split_drag
                                    .filter(|active| active.block_id == block_id)
                            };
                            let Some(drag) = drag else {
                                return;
                            };
                            if event.pressed_button != Some(MouseButton::Left) {
                                drag_move_state.borrow_mut().split_drag = None;
                                return;
                            }
                            let current_x: f32 = event.position.x.into();
                            let delta_ratio =
                                (current_x - drag.start_x) / drag.container_width.max(1.0);
                            let next_ratio = (drag.start_ratio + delta_ratio)
                                .clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
                            let changed = {
                                let mut runtime = drag_move_state.borrow_mut();
                                let prev = runtime.split_ratio(block_id);
                                if (prev - next_ratio).abs() > 0.004 {
                                    runtime.set_split_ratio(block_id, next_ratio);
                                    true
                                } else {
                                    false
                                }
                            };
                            if changed && let Some(view) = drag_move_parent.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.invalidate_block_layout(block_id, cx);
                                });
                            }
                        })
                        .on_mouse_up(MouseButton::Left, move |_event, _window, _cx| {
                            let mut runtime = drag_end_state.borrow_mut();
                            if runtime
                                .split_drag
                                .is_some_and(|active| active.block_id == block_id)
                            {
                                runtime.split_drag = None;
                            }
                        })
                        .on_mouse_up_out(MouseButton::Left, move |_event, _window, _cx| {
                            let mut runtime = drag_end_out_state.borrow_mut();
                            if runtime
                                .split_drag
                                .is_some_and(|active| active.block_id == block_id)
                            {
                                runtime.split_drag = None;
                            }
                        })
                        .child(
                            div()
                                .w(px(left_w))
                                .h_full()
                                .flex_none()
                                .overflow_hidden()
                                .child(editor_entity),
                        )
                        .child(divider)
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .h_full()
                                .overflow_hidden()
                                .bg(MermaidTheme::resolve(theme).stage_background)
                                .child(diagram_pane),
                        )
                        .into_any_element()
                } else {
                    let source_h = measure_source_body_height(&context.data.source, total_w, zoom);
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .w_full()
                                .h(px(source_h))
                                .flex_none()
                                .overflow_hidden()
                                .border_b_1()
                                .border_color(theme.ui.separator)
                                .child(editor_entity),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_h(px(0.0))
                                .w_full()
                                .overflow_hidden()
                                .bg(MermaidTheme::resolve(theme).stage_background)
                                .child(diagram_pane),
                        )
                        .into_any_element()
                }
            }
        };

        let header = build_header_bar(
            block_id,
            &context.data.source,
            mode,
            copied,
            hovered || copied,
            zoom_target,
            policy,
            zoom,
            theme,
            Rc::clone(&self.state),
            parent_view.clone(),
            editor_entity,
            label,
        );

        let hover_state = Rc::clone(&self.state);
        let hover_parent = parent_view;
        let mermaid_theme = MermaidTheme::resolve(theme);
        let card = div()
            .id(("mermaid-card", block_id.0))
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(theme.ui.font_family.clone())
            .flex()
            .flex_col()
            .rounded(px(pt_to_px(theme.ui.card_radius, zoom)))
            .border_1()
            .border_color(mermaid_theme.card_border)
            .bg(mermaid_theme.card_background)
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
            .child(header)
            .child(body)
            .into_any_element();

        Some(CustomRenderOutput::Element(card))
    }

    fn plain_text(&self, data: &MermaidData) -> Option<String> {
        Some(format!("```{}\n{}\n```", S::KIND, data.source))
    }

    fn html(&self, data: &MermaidData) -> Option<String> {
        let escaped_source = escape_html(&data.source);
        let kind = S::KIND;
        match data
            .caption
            .as_deref()
            .filter(|caption| !caption.trim().is_empty())
        {
            Some(caption) => Some(format!(
                "<figure data-{kind}=\"true\"><pre><code class=\"language-{kind}\">{escaped_source}</code></pre><figcaption>{}</figcaption></figure>",
                escape_html(caption)
            )),
            None => Some(format!(
                "<figure data-{kind}=\"true\"><pre><code class=\"language-{kind}\">{escaped_source}</code></pre></figure>"
            )),
        }
    }
}

pub(super) enum DiagramVisual {
    Image {
        image: Arc<RenderImage>,
        display_width: f32,
        display_height: f32,
        view_box: SvgViewBox,
        labels: Vec<MermaidSvgLabel>,
        inline_error: Option<MermaidRenderError>,
    },
    Loading,
    Error(MermaidRenderError),
}
