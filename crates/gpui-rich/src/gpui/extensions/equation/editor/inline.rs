use super::*;

/// Compact anchored popover editor for editing an inline LaTeX equation in place.
pub(crate) struct InlineEquationPopoverEditor {
    pub(super) block_id: BlockId,
    pub(super) object_id: InlineObjectId,
    pub(super) initial_source: String,
    pub(super) last_synced_source: String,
    pub(super) parent_view: WeakEntity<RichDocumentView>,
    pub(super) editor_view: Entity<RichDocumentView>,
    pub(super) theme: RichTheme,
    pub(super) zoom: f32,
    pub(super) error_message: Option<String>,
    pub(super) syncing_from_parent: bool,
    pub(super) _mutation_subscription: Subscription,
}

impl InlineEquationPopoverEditor {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        block_id: BlockId,
        object_id: InlineObjectId,
        source: &str,
        theme: &RichTheme,
        zoom: f32,
        parent_view: WeakEntity<RichDocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let document = build_source_document(source, true, theme.ui.mono_font_family.as_ref());
        let policy = plain_text_editor_policy(true);
        let editor_theme = source_editor_theme(theme);
        let editor_view = cx.new(|cx| {
            let mut view = RichDocumentView::new_with_config(
                document,
                ViewConfig {
                    policy,
                    theme: ThemeSource::Explicit(Box::new(editor_theme)),
                    ..Default::default()
                },
                cx,
            );
            view.dispatch_programmatic_command(RichCommand::SetZoom(zoom), cx);
            view
        });
        let focus_handle = editor_view.read(cx).focus_handle.clone();
        window.focus(&focus_handle, cx);

        let mutation_subscription = cx.subscribe(
            &editor_view,
            |this, _editor, event: &RichDocumentEvent, cx| {
                if this.syncing_from_parent {
                    return;
                }
                if matches!(event, RichDocumentEvent::DocumentMutated { .. }) {
                    this.sync_to_parent(cx);
                }
            },
        );
        Self {
            block_id,
            object_id,
            initial_source: source.to_owned(),
            last_synced_source: source.to_owned(),
            parent_view,
            editor_view,
            theme: theme.clone(),
            zoom,
            error_message: None,
            syncing_from_parent: false,
            _mutation_subscription: mutation_subscription,
        }
    }

    pub(crate) fn sync(
        &mut self,
        source: &str,
        error_message: Option<String>,
        theme: &RichTheme,
        zoom: f32,
        cx: &mut Context<Self>,
    ) {
        let source_changed = self.last_synced_source != source;
        let error_changed = self.error_message != error_message;
        let theme_changed = self.theme != *theme;
        let mono_font_changed = self.theme.ui.mono_font_family != theme.ui.mono_font_family;
        let zoom_changed = (self.zoom - zoom).abs() > 0.001;
        if !source_changed && !error_changed && !theme_changed && !zoom_changed {
            return;
        }
        self.error_message = error_message;
        self.theme = theme.clone();
        self.zoom = zoom;

        if source_changed {
            self.syncing_from_parent = true;
            self.last_synced_source = source.to_owned();
            let replacement =
                build_source_document(source, true, theme.ui.mono_font_family.as_ref());
            self.editor_view.update(cx, |view, cx| {
                view.replace_document(replacement, cx);
            });
            self.syncing_from_parent = false;
        }

        if theme_changed || zoom_changed {
            let next_theme = source_editor_theme(theme);
            let next_mono_font = mono_font_changed.then(|| theme.ui.mono_font_family.clone());
            self.editor_view.update(cx, |view, cx| {
                if let Some(mono_font) = next_mono_font {
                    view.document.config.default_style.font_family = mono_font.as_ref().into();
                    if let Some(normal) = view.document.stylesheet.styles.get_mut(&StyleId::NORMAL)
                    {
                        normal.text.font_family = Some(mono_font.as_ref().into());
                    }
                    view.flow.invalidate_all();
                }
                if theme_changed {
                    view.configure(
                        ViewConfigPatch {
                            theme: ConfigChange::Set(ThemeSource::Explicit(Box::new(next_theme))),
                            ..ViewConfigPatch::default()
                        },
                        cx,
                    );
                }
                if zoom_changed {
                    view.dispatch_programmatic_command(RichCommand::SetZoom(zoom), cx);
                }
            });
        }
        cx.notify();
    }

    pub(crate) fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus_handle = self.editor_view.read(cx).focus_handle.clone();
        window.focus(&focus_handle, cx);
    }

    pub(super) fn sync_to_parent(&mut self, cx: &mut Context<Self>) {
        let next_source = read_plain_source(self.editor_view.read(cx))
            .replace("\r\n", " ")
            .replace(['\n', '\r'], " ");
        if next_source == self.last_synced_source {
            return;
        }
        self.last_synced_source = next_source.clone();
        let block_id = self.block_id;
        let object_id = self.object_id;
        if let Some(parent) = self.parent_view.upgrade() {
            parent.update(cx, |view, cx| {
                view.dispatch_extension_command(
                    UpdateInlineEquation {
                        block_id,
                        object_id,
                        source: next_source,
                    },
                    cx,
                );
            });
        }
        cx.notify();
    }

    pub(super) fn commit_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_to_parent(cx);
        if let Some(parent) = self.parent_view.upgrade() {
            parent.update(cx, |view, cx| {
                view.dispatch_extension_command(CloseInlineEquationEditor, cx);
                window.focus(&view.focus_handle, cx);
            });
        }
    }

    pub(super) fn cancel_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.last_synced_source != self.initial_source {
            let revert_source = self.initial_source.clone();
            self.last_synced_source = revert_source.clone();
            if let Some(parent) = self.parent_view.upgrade() {
                parent.update(cx, |view, cx| {
                    view.dispatch_extension_command(
                        UpdateInlineEquation {
                            block_id: self.block_id,
                            object_id: self.object_id,
                            source: revert_source,
                        },
                        cx,
                    );
                });
            }
        }
        if let Some(parent) = self.parent_view.upgrade() {
            parent.update(cx, |view, cx| {
                view.dispatch_extension_command(CloseInlineEquationEditor, cx);
                window.focus(&view.focus_handle, cx);
            });
        }
    }
}

fn estimate_inline_input_height(source: &str, inner_width_px: f32, zoom: f32) -> f32 {
    let text_width_px = (inner_width_px - pt_to_px(16.0, zoom)).max(60.0);
    let chars_per_line = (text_width_px / pt_to_px(6.4, zoom)).floor().max(12.0) as usize;
    let mut lines = 1usize;
    let mut column = 0usize;
    for token in source.split_inclusive(char::is_whitespace) {
        let token_length = token.chars().count();
        if column > 0 && column + token_length > chars_per_line {
            lines += 1;
            column = 0;
        }
        if token_length > chars_per_line {
            let extra_lines = (token_length - 1) / chars_per_line;
            lines += extra_lines;
            column = token_length - extra_lines * chars_per_line;
        } else {
            column += token_length;
        }
    }
    let clamped_lines = lines.clamp(1, 6) as f32;
    pt_to_px(12.0 + clamped_lines * 15.0, zoom) + 2.0
}

impl Render for InlineEquationPopoverEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = &self.theme;
        let pad_xs = theme.ui.spacing_xs;
        let pad_sm = theme.ui.spacing_sm;
        let text_xs = theme.ui.text_xs;
        let viewport_width = f32::from(window.viewport_size().width);
        let max_width = (viewport_width - 16.0).clamp(1.0, 420.0);
        let min_width = 240.0_f32.min(max_width);
        let width_px = pt_to_px(256.0, self.zoom).clamp(min_width, max_width);
        let editor_focused = self.editor_view.read(cx).focus_handle.is_focused(window);
        let inner_width_px = (width_px - 2.0 * pad_sm - 2.0).max(120.0);
        let min_input_height_px = pt_to_px(44.0, self.zoom).max(48.0);
        let max_input_height_px = pt_to_px(140.0, self.zoom).max(140.0);
        let estimated_height_px =
            estimate_inline_input_height(&self.last_synced_source, inner_width_px, self.zoom);
        let laid_out_height_px = self.editor_view.read(cx).flow.total_height();
        let measured_height_px = if laid_out_height_px > 1.0 {
            laid_out_height_px + 2.0
        } else {
            0.0
        };
        let input_h = estimated_height_px
            .max(measured_height_px)
            .clamp(min_input_height_px, max_input_height_px);
        let cancel_hover_bg = theme.ui.control_hover_background;
        let primary_hover_bg = theme.ui.primary_hover_background;

        let mut container = div()
            .id(("inline-equation-popover", self.object_id.0))
            .w(px(width_px))
            .p(px(pad_sm))
            .font_family(theme.ui.font_family.clone())
            .rounded(px(theme.ui.popover_radius))
            .bg(theme.ui.popover_background)
            .border_1()
            .border_color(theme.ui.popover_border)
            .shadow(theme.ui.popover_shadow.clone())
            .flex()
            .flex_col()
            .gap(px((pad_xs * 1.5).max(4.0)))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.cancel_and_close(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "enter" {
                    this.commit_and_close(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(text_xs))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.canvas.muted_text)
                            .child("Equation"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(pad_xs))
                            .child(
                                gpui_kit::base::Button::new(("inline-eq-cancel", self.object_id.0))
                                    .focusable(false)
                                    .px(px((pad_xs * 1.5).max(4.0)))
                                    .py(px((pad_xs * 0.5).max(2.0)))
                                    .rounded(px(theme.ui.control_radius))
                                    .text_size(px((text_xs - 0.5).max(9.0)))
                                    .text_color(theme.ui.control_foreground)
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(cancel_hover_bg))
                                    .on_click(cx.listener(|this, _event, window, cx| {
                                        this.cancel_and_close(window, cx);
                                    }))
                                    .child("Cancel"),
                            )
                            .child(
                                gpui_kit::base::Button::new(("inline-eq-done", self.object_id.0))
                                    .focusable(false)
                                    .px(px((pad_xs * 1.75).max(6.0)))
                                    .py(px((pad_xs * 0.5).max(2.0)))
                                    .rounded(px(theme.ui.control_radius))
                                    .bg(theme.ui.primary_background)
                                    .text_size(px((text_xs - 0.5).max(9.0)))
                                    .text_color(theme.ui.primary_foreground)
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(primary_hover_bg))
                                    .on_click(cx.listener(|this, _event, window, cx| {
                                        this.commit_and_close(window, cx);
                                    }))
                                    .child("Done"),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(input_h))
                    .rounded(px(theme.ui.control_radius))
                    .border_1()
                    .border_color(if editor_focused {
                        theme.ui.input_focus_border
                    } else {
                        theme.ui.input_border
                    })
                    .bg(theme.ui.input_background)
                    .overflow_hidden()
                    .child(self.editor_view.clone()),
            );

        if let Some(error) = &self.error_message {
            container = container.child(
                div()
                    .px(px((pad_xs * 1.5).max(4.0)))
                    .py(px((pad_xs * 0.75).max(2.0)))
                    .rounded(px(theme.ui.control_radius))
                    .bg(theme.ui.danger_background)
                    .border_1()
                    .border_color(theme.ui.danger_border)
                    .text_size(px((text_xs - 0.5).max(9.0)))
                    .text_color(theme.ui.danger_foreground)
                    .child(error.clone()),
            );
        }

        container
    }
}
