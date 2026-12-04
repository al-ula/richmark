use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn build_header_bar(
    block_id: BlockId,
    source: &str,
    mode: MermaidViewMode,
    copied: bool,
    policy: InteractionPolicy,
    zoom: f32,
    theme: &RichTheme,
    state: Rc<RefCell<MermaidRuntimeState>>,
    parent_view: WeakEntity<RichDocumentView>,
    editor_entity: Option<Entity<MermaidSourceEditor>>,
    label: &'static str,
) -> impl IntoElement {
    let show_copy = policy.can_copy_code();
    let show_modes = policy.editing.enabled || policy.can_copy_code();
    let owned_source = source.to_owned();
    let copy_state = Rc::clone(&state);
    let copy_parent = parent_view.clone();
    let copy_editor = editor_entity;

    let mode_tab = |id_prefix: &'static str,
                    label: &'static str,
                    target_mode: MermaidViewMode,
                    active: bool,
                    position: usize| {
        let active_bg = theme.ui.control_active_background;
        let active_fg = theme.ui.control_active_foreground;
        let hover_bg = theme.ui.control_hover_background;
        let parent_for_mode = parent_view.clone();
        gpui_kit::base::Tab::new((id_prefix, block_id.0))
            .selected(active)
            .set_position(position, 3)
            .h(px(pt_to_px(13.0, zoom)))
            .px(px(pt_to_px(6.0, zoom)))
            .rounded(px(pt_to_px((theme.ui.control_radius - 1.0).max(2.0), zoom)))
            .text_size(px(pt_to_px(8.0, zoom)))
            .text_color(theme.ui.control_foreground)
            .cursor_pointer()
            .styles(move |styles| {
                styles.selected(move |style| style.bg(active_bg).text_color(active_fg))
            })
            .hover(move |style| if active { style } else { style.bg(hover_bg) })
            .on_click(move |_event, _window, cx| {
                if let Some(view) = parent_for_mode.upgrade() {
                    view.update(cx, |view, cx| {
                        view.dispatch_extension_command(
                            SetMermaidViewMode {
                                block_id,
                                mode: target_mode,
                            },
                            cx,
                        );
                    });
                }
            })
            .child(label)
    };

    let show_divider = mode != MermaidViewMode::Diagram;

    div()
        .w_full()
        .h(px(pt_to_px(CARD_HEADER_HEIGHT_PT, zoom)))
        .flex_none()
        .px(px(pt_to_px(10.0, zoom)))
        .flex()
        .items_center()
        .justify_between()
        .when(show_divider, |bar| {
            bar.border_b_1().border_color(theme.ui.separator)
        })
        .child(
            div()
                .text_size(px(pt_to_px(8.5, zoom)))
                .line_height(px(pt_to_px(8.5 * 1.25, zoom)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.canvas.muted_text)
                .child(label),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(pt_to_px(4.0, zoom)))
                .when(show_modes, |row| {
                    row.child(
                        gpui_kit::base::Tabs::new(("mermaid-mode-tabs", block_id.0))
                            .flex()
                            .items_center()
                            .gap(px(pt_to_px(1.5, zoom)))
                            .p(px(pt_to_px(1.5, zoom)))
                            .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
                            .border_1()
                            .border_color(theme.ui.control_border)
                            .bg(theme.ui.control_background)
                            .child(mode_tab(
                                "mermaid-mode-diagram",
                                "Diagram",
                                MermaidViewMode::Diagram,
                                mode == MermaidViewMode::Diagram,
                                1,
                            ))
                            .child(mode_tab(
                                "mermaid-mode-split",
                                "Split",
                                MermaidViewMode::Split,
                                mode == MermaidViewMode::Split,
                                2,
                            ))
                            .child(mode_tab(
                                "mermaid-mode-source",
                                "Source",
                                MermaidViewMode::Source,
                                mode == MermaidViewMode::Source,
                                3,
                            )),
                    )
                })
                .when(show_copy, |row| {
                    let (bg, hover_bg, border, fg, label) = if copied {
                        (
                            theme.ui.control_active_background,
                            theme.ui.control_active_background,
                            theme.ui.control_active_border,
                            theme.ui.control_active_foreground,
                            "Copied",
                        )
                    } else {
                        (
                            theme.ui.control_background,
                            theme.ui.control_hover_background,
                            theme.ui.control_border,
                            theme.ui.control_foreground,
                            "Copy",
                        )
                    };
                    row.child(
                        style_header_button(
                            ("mermaid-copy", block_id.0),
                            zoom,
                            theme.ui.control_radius,
                            bg,
                            hover_bg,
                            border,
                            fg,
                            copied,
                        )
                        .min_w(px(pt_to_px(42.0, zoom)))
                        .on_click(move |_event, _window, cx| {
                            let text = copy_editor
                                .as_ref()
                                .map(|editor| editor.read(cx).current_source(cx))
                                .unwrap_or_else(|| owned_source.clone());
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            let weak_state = Rc::downgrade(&copy_state);
                            let parent_for_timer = copy_parent.clone();
                            let reset_task = cx.spawn(async move |async_app: &mut AsyncApp| {
                                async_app
                                    .background_executor()
                                    .timer(COPY_FEEDBACK_DURATION)
                                    .await;
                                async_app.update(|cx| {
                                    if let Some(state_rc) = weak_state.upgrade() {
                                        let mut runtime = state_rc.borrow_mut();
                                        if runtime.copied_block == Some(block_id) {
                                            runtime.copied_block = None;
                                        }
                                        runtime.copy_reset_task = None;
                                    }
                                    if let Some(view) = parent_for_timer.upgrade() {
                                        view.update(cx, |_, cx| cx.notify());
                                    }
                                });
                            });
                            {
                                let mut runtime = copy_state.borrow_mut();
                                runtime.copied_block = Some(block_id);
                                runtime.copy_reset_task = Some(reset_task);
                            }
                            if let Some(view) = copy_parent.upgrade() {
                                view.update(cx, |_, cx| cx.notify());
                            }
                        })
                        .child(label),
                    )
                }),
        )
}
