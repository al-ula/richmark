use super::background_rendering::prepare_overlay_diagram_image;
use super::*;
use crate::gpui::overlay::OverlayId;
use crate::gpui::overlay::zoom_viewer::{
    MEDIA_ZOOM_OVERLAY_ID, OverlayCloseCallback, OverlayNotifyCallback, ZoomOverlayState,
    build_zoom_overlay_element, build_zoom_trigger_button, overlay_stage_size,
    register_media_zoom_overlay,
};
use gpui_kit::{SharedString, StatefulInteractiveElement};

#[allow(clippy::too_many_arguments)]
pub(super) fn build_diagram_body(
    block_id: BlockId,
    source: &str,
    caption: Option<&str>,
    visual: DiagramVisual,
    policy: InteractionPolicy,
    zoom: f32,
    theme: &RichTheme,
    state: Rc<RefCell<MermaidRuntimeState>>,
    parent_view: WeakEntity<RichDocumentView>,
    active_label_edit: Option<(String, usize, Entity<MermaidLabelEditor>)>,
    label: &'static str,
    direct_label_edit: bool,
) -> gpui_kit::AnyElement {
    let pad_x = pt_to_px(CARD_PAD_X_PT, zoom);
    let pad_top = pt_to_px(CARD_PAD_TOP_PT, zoom);
    let pad_bottom = pt_to_px(CARD_PAD_BOTTOM_PT, zoom);
    let clean_caption = caption
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);

    let mut footer_error: Option<MermaidRenderError> = None;

    let main_content = match visual {
        DiagramVisual::Image {
            image,
            display_width,
            display_height,
            view_box,
            labels,
            inline_error,
        } => {
            footer_error = inline_error;
            let can_direct_edit =
                direct_label_edit && policy.editing.enabled && footer_error.is_none();

            let paint_element = canvas(
                |_bounds, _window, _cx| (),
                move |bounds, (), window, _cx| {
                    if let Err(error) = window.paint_image(
                        bounds,
                        bounds,
                        Corners::all(px(0.0)),
                        Arc::clone(&image),
                        0,
                        false,
                    ) {
                        eprintln!(
                            "rich-gpui: failed to paint Mermaid diagram {block_id:?}: {error}"
                        );
                    }
                },
            )
            .w(px(display_width))
            .h(px(display_height));

            let mut label_overlays: Vec<gpui_kit::AnyElement> = Vec::new();
            if can_direct_edit {
                let scale_x = display_width / view_box.width.max(1.0);
                let scale_y = display_height / view_box.height.max(1.0);
                let hit_pad = pt_to_px(2.5, zoom);

                for (label_index, label) in labels.iter().enumerate() {
                    let Some(matched) =
                        find_editable_mermaid_label(source, &label.text, label.occurrence)
                    else {
                        continue;
                    };

                    let left = ((label.x - view_box.x) * scale_x - hit_pad)
                        .clamp(0.0, (display_width - 12.0).max(0.0));
                    let top = ((label.y - view_box.y) * scale_y - hit_pad)
                        .clamp(0.0, (display_height - 12.0).max(0.0));
                    let rect_w = (label.width * scale_x + hit_pad * 2.0)
                        .clamp(16.0, (display_width - left).max(16.0));
                    let rect_h = (label.height * scale_y + hit_pad * 2.0)
                        .clamp(16.0, (display_height - top).max(16.0));

                    let is_active =
                        active_label_edit
                            .as_ref()
                            .is_some_and(|(active_text, active_occ, _)| {
                                *active_text == label.text && *active_occ == label.occurrence
                            });

                    if is_active && let Some((_, _, active_editor)) = &active_label_edit {
                        let min_editor_w = pt_to_px(108.0, zoom);
                        let editor_w = (rect_w + pt_to_px(28.0, zoom))
                            .max(min_editor_w)
                            .min(display_width.max(min_editor_w));
                        let editor_h = rect_h.max(pt_to_px(22.0, zoom));
                        let center_x = left + rect_w * 0.5;
                        let center_y = top + rect_h * 0.5;
                        let editor_left = (center_x - editor_w * 0.5)
                            .clamp(0.0, (display_width - editor_w).max(0.0));
                        let editor_top = (center_y - editor_h * 0.5)
                            .clamp(0.0, (display_height - editor_h).max(0.0));

                        label_overlays.push(
                            div()
                                .absolute()
                                .left(px(editor_left))
                                .top(px(editor_top))
                                .w(px(editor_w))
                                .h(px(editor_h))
                                .child(active_editor.clone())
                                .into_any_element(),
                        );
                    } else {
                        let click_state = Rc::clone(&state);
                        let click_parent = parent_view.clone();
                        let click_theme = theme.clone();
                        let original_label = label.text.clone();
                        let initial_text = matched.display_text;
                        let occurrence = label.occurrence;
                        let element_id = block_id
                            .0
                            .wrapping_mul(1024)
                            .wrapping_add(label_index as u64);

                        label_overlays.push(
                            div()
                                .id(("mermaid-label", element_id))
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .w(px(rect_w))
                                .h(px(rect_h))
                                .rounded(px(pt_to_px(3.0, zoom)))
                                .border_1()
                                .border_color(Hsla::transparent_black())
                                .cursor_text()
                                .hover(|style| {
                                    style
                                        .bg(theme.ui.control_active_background)
                                        .border_color(theme.ui.focus_ring.alpha(0.65))
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    let previous_editor = {
                                        click_state
                                            .borrow_mut()
                                            .active_label_edit
                                            .take()
                                            .map(|edit| edit.editor)
                                    };
                                    if let Some(previous) = previous_editor {
                                        previous.update(cx, |editor, cx| {
                                            editor.commit(false, window, cx);
                                        });
                                    }

                                    let dismiss_state = Rc::downgrade(&click_state);
                                    let on_dismiss = Box::new(move |_cx: &mut App| {
                                        if let Some(state_rc) = dismiss_state.upgrade() {
                                            state_rc.borrow_mut().active_label_edit = None;
                                        }
                                    });
                                    let label_for_edit = original_label.clone();
                                    let text_for_edit = initial_text.clone();
                                    let theme_for_edit = click_theme.clone();
                                    let parent_for_edit = click_parent.clone();
                                    let editor = cx.new(|cx| {
                                        MermaidLabelEditor::new(
                                            block_id,
                                            label_for_edit,
                                            text_for_edit,
                                            occurrence,
                                            &theme_for_edit,
                                            zoom,
                                            parent_for_edit,
                                            on_dismiss,
                                            window,
                                            cx,
                                        )
                                    });
                                    click_state.borrow_mut().active_label_edit =
                                        Some(ActiveLabelEdit {
                                            block_id,
                                            label_text: original_label.clone(),
                                            occurrence,
                                            editor,
                                        });
                                    if let Some(view) = click_parent.upgrade() {
                                        view.update(cx, |_, cx| cx.notify());
                                    }
                                    cx.stop_propagation();
                                })
                                .into_any_element(),
                        );
                    }
                }
            }

            let diagram_stage = div()
                .relative()
                .w(px(display_width))
                .h(px(display_height))
                .child(paint_element)
                .children(label_overlays);

            let stage_hovered = state.borrow().hovered_stage_block == Some(block_id);
            let hover_state = Rc::clone(&state);
            let hover_parent = parent_view.clone();
            let open_state = Rc::clone(&state);
            let open_parent = parent_view.clone();
            let fallback_source = source.to_owned();
            let fallback_caption = clean_caption.clone();
            let fallback_intrinsic = (view_box.width.max(1.0), view_box.height.max(1.0));

            div()
                .id(("mermaid-diagram-stage", block_id.0))
                .relative()
                .flex_1()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .on_hover(move |hovered, _window, cx| {
                    let changed = {
                        let mut runtime = hover_state.borrow_mut();
                        if *hovered {
                            if runtime.hovered_stage_block != Some(block_id) {
                                runtime.hovered_stage_block = Some(block_id);
                                true
                            } else {
                                false
                            }
                        } else if runtime.hovered_stage_block == Some(block_id) {
                            runtime.hovered_stage_block = None;
                            true
                        } else {
                            false
                        }
                    };
                    if changed && let Some(view) = hover_parent.upgrade() {
                        view.update(cx, |_, cx| cx.notify());
                    }
                })
                .child(diagram_stage)
                .when(stage_hovered, |container| {
                    let trigger_state = Rc::clone(&open_state);
                    let trigger_parent = open_parent.clone();
                    let trigger_source = fallback_source.clone();
                    let trigger_caption = fallback_caption.clone();
                    container.child(
                        div()
                            .absolute()
                            .right(px(pt_to_px(8.0, zoom)))
                            .bottom(px(pt_to_px(8.0, zoom)))
                            .child(build_zoom_trigger_button(
                                ("mermaid-zoom-open", block_id.0),
                                zoom,
                                theme,
                                move |_window, cx| {
                                    open_mermaid_zoom_overlay(
                                        block_id,
                                        label,
                                        trigger_source.clone(),
                                        trigger_caption.clone(),
                                        fallback_intrinsic,
                                        Rc::clone(&trigger_state),
                                        trigger_parent.clone(),
                                        cx,
                                    );
                                },
                            )),
                    )
                })
                .into_any_element()
        }
        DiagramVisual::Loading => div()
            .flex_1()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(pt_to_px(9.5, zoom)))
            .text_color(theme.canvas.muted_text)
            .child("Rendering…")
            .into_any_element(),
        DiagramVisual::Error(error) => {
            let snippet = source.lines().take(4).collect::<Vec<_>>().join("\n");
            let split_parent = parent_view.clone();
            div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(pt_to_px(6.0, zoom)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(pt_to_px(8.0, zoom)))
                        .child(
                            div()
                                .text_size(px(pt_to_px(9.0, zoom)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.ui.danger_foreground)
                                .child(format!("{label} error: {error}")),
                        )
                        .when(policy.editing.enabled, |row| {
                            row.child(
                                style_header_button(
                                    ("mermaid-error-split", block_id.0),
                                    zoom,
                                    theme.ui.control_radius,
                                    theme.ui.control_background,
                                    theme.ui.control_hover_background,
                                    theme.ui.control_border,
                                    theme.ui.control_foreground,
                                    false,
                                )
                                .on_click(move |_event, _window, cx| {
                                    if let Some(view) = split_parent.upgrade() {
                                        view.update(cx, |view, cx| {
                                            view.dispatch_extension_command(
                                                SetMermaidViewMode {
                                                    block_id,
                                                    mode: MermaidViewMode::Split,
                                                },
                                                cx,
                                            );
                                        });
                                    }
                                })
                                .child("Split"),
                            )
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .p(px(pt_to_px(6.0, zoom)))
                        .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
                        .border_1()
                        .border_color(theme.ui.danger_border)
                        .bg(theme.ui.danger_background)
                        .font_family(theme.ui.mono_font_family.clone())
                        .text_size(px(pt_to_px(8.5, zoom)))
                        .text_color(theme.ui.danger_foreground)
                        .child(snippet),
                )
                .into_any_element()
        }
    };

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .px(px(pad_x))
        .pt(px(pad_top))
        .pb(px(pad_bottom))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(pt_to_px(4.0, zoom)))
        .child(main_content)
        .when_some(footer_error, |container, error| {
            container.child(
                div()
                    .w_full()
                    .px(px(pt_to_px(6.0, zoom)))
                    .py(px(pt_to_px(3.0, zoom)))
                    .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
                    .border_1()
                    .border_color(theme.ui.danger_border)
                    .bg(theme.ui.danger_background)
                    .text_size(px(pt_to_px(8.0, zoom)))
                    .text_color(theme.ui.danger_foreground)
                    .child(format!("{label} error: {error}")),
            )
        })
        .when_some(clean_caption, |container, text| {
            container.child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .text_size(px(pt_to_px(8.5, zoom)))
                    .text_color(theme.canvas.muted_text)
                    .child(text),
            )
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn open_mermaid_zoom_overlay(
    block_id: BlockId,
    label: &'static str,
    fallback_source: String,
    fallback_caption: Option<String>,
    fallback_intrinsic: (f32, f32),
    runtime_state: Rc<RefCell<MermaidRuntimeState>>,
    parent_view: WeakEntity<RichDocumentView>,
    cx: &mut App,
) {
    {
        let mut runtime = runtime_state.borrow_mut();
        if runtime.hovered_stage_block == Some(block_id) {
            runtime.hovered_stage_block = None;
        }
    }
    let Some(view) = parent_view.upgrade() else {
        return;
    };
    let overlay_state = Rc::new(RefCell::new(ZoomOverlayState::default()));
    let render_runtime = Rc::clone(&runtime_state);
    let render_overlay_state = Rc::clone(&overlay_state);
    let render_parent = parent_view.clone();
    let dismiss_noop: Rc<dyn Fn()> = Rc::new(|| {});

    view.update(cx, |view, cx| {
        register_media_zoom_overlay(
            view,
            move |overlay_ctx, window, cx| {
                let (source, caption) = overlay_ctx
                    .view
                    .read(cx)
                    .document()
                    .find_block(block_id)
                    .and_then(|block| read_diagram_data(&block.kind))
                    .map(|data| {
                        let clean_cap = data
                            .caption
                            .as_deref()
                            .map(str::trim)
                            .filter(|text| !text.is_empty())
                            .map(str::to_owned);
                        (data.source.clone(), clean_cap)
                    })
                    .unwrap_or_else(|| (fallback_source.clone(), fallback_caption.clone()));

                let palette = palette_from_rich_theme(overlay_ctx.theme);
                let (stage_w, stage_h) = overlay_stage_size(overlay_ctx.viewport_bounds);
                let initial_intrinsic = {
                    let runtime = render_runtime.borrow();
                    let compile_key = CompileKey {
                        source_hash: hash_mermaid_source(&source),
                        theme_hash: palette.fingerprint(),
                    };
                    match runtime.peek_compiled(compile_key) {
                        Some(CompiledDiagram::Ready {
                            intrinsic_width,
                            intrinsic_height,
                            ..
                        }) => (*intrinsic_width, *intrinsic_height),
                        _ => runtime
                            .last_valid_diagram
                            .get(&block_id)
                            .map(|last| (last.intrinsic_width, last.intrinsic_height))
                            .unwrap_or(fallback_intrinsic),
                    }
                };

                let effective_scale = render_overlay_state.borrow().effective_scale(
                    initial_intrinsic.0,
                    initial_intrinsic.1,
                    stage_w,
                    stage_h,
                );
                let display_w = (initial_intrinsic.0 * effective_scale).max(16.0);
                let display_h = (initial_intrinsic.1 * effective_scale).max(16.0);
                let scale_factor = window.scale_factor().max(1.0);

                let (intrinsic_size, image) = prepare_overlay_diagram_image(
                    &render_runtime,
                    block_id,
                    &source,
                    palette,
                    display_w,
                    display_h,
                    scale_factor,
                    cx,
                );

                let close_parent = render_parent.clone();
                let on_close: OverlayCloseCallback = Rc::new(move |_window, cx| {
                    if let Some(view) = close_parent.upgrade() {
                        view.update(cx, |view, cx| {
                            view.remove_overlay(&OverlayId::new(MEDIA_ZOOM_OVERLAY_ID), cx);
                        });
                    }
                });
                let notify_parent = render_parent.clone();
                let on_notify: OverlayNotifyCallback = Rc::new(move |cx| {
                    if let Some(view) = notify_parent.upgrade() {
                        view.update(cx, |_, cx| cx.notify());
                    }
                });

                build_zoom_overlay_element(
                    SharedString::from(label),
                    caption.map(SharedString::from),
                    intrinsic_size,
                    image,
                    overlay_ctx.viewport_bounds,
                    overlay_ctx.theme,
                    Rc::clone(&render_overlay_state),
                    on_close,
                    on_notify,
                )
            },
            dismiss_noop,
            cx,
        );
    });
}

pub(super) fn fit_diagram_size(
    intrinsic_width: f32,
    intrinsic_height: f32,
    max_width: f32,
    max_height: f32,
    zoom: f32,
) -> (f32, f32) {
    let safe_w = intrinsic_width.max(1.0);
    let safe_h = intrinsic_height.max(1.0);
    let desired_w = safe_w * zoom;
    let desired_h = safe_h * zoom;
    let scale = (max_width / desired_w).min(max_height / desired_h).min(1.0);
    ((desired_w * scale).max(16.0), (desired_h * scale).max(16.0))
}

pub(super) fn quantize_device_px(raw: f32) -> u32 {
    let clamped = raw.clamp(16.0, 8192.0).round() as u32;
    clamped.div_ceil(16) * 16
}

pub(super) fn palette_from_rich_theme(theme: &RichTheme) -> MermaidThemePalette {
    MermaidTheme::resolve(theme).palette
}

pub(super) fn escape_html(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for character in raw.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}
