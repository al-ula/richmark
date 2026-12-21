//! GPUI measurement and rendering for the collapsible frontmatter properties card.

mod fields;

use self::fields::{
    ERROR_BANNER_HEIGHT_PT, build_error_banner, build_error_fields_body, build_fields_body,
    measure_error_fields_height, measure_fields_height,
};
use super::editor::FrontmatterSourceEditor;
use super::extension::{FrontmatterRuntimeState, SetFrontmatterCardState};
use super::parse::{FrontmatterEntry, FrontmatterParseError, count_frontmatter_fields};
use super::{FrontmatterCardView, FrontmatterData, FrontmatterSpec};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, ClipboardItem, FontWeight, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, px,
};
use gpui_rich::gpui::extension::{
    BlockLeafMeasureContext, BlockRenderContext, BlockRenderer, CustomRenderOutput,
};
use gpui_rich::gpui::theme::RichTheme;
use gpui_rich::gpui::view::RichDocumentView;
use gpui_rich::layout::geometry::{Size, pt_to_px};
use gpui_rich::model::block::BlockId;
use gpui_rich::model::command::InteractionPolicy;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

const CARD_HEADER_HEIGHT_PT: f32 = 28.0;
pub(super) const CARD_PAD_X_PT: f32 = 10.0;
const SOURCE_EDITOR_LINE_HEIGHT_PT: f32 = 17.0;
const SOURCE_EDITOR_MIN_HEIGHT_PT: f32 = 76.0;
const SOURCE_EDITOR_MAX_HEIGHT_PT: f32 = 300.0;
const CONTROL_HEIGHT_PT: f32 = 20.0;
const COPY_FEEDBACK_DURATION: Duration = Duration::from_millis(1200);

pub(super) struct FrontmatterBlockRenderer {
    state: Rc<RefCell<FrontmatterRuntimeState>>,
}

impl FrontmatterBlockRenderer {
    pub(super) fn new(state: Rc<RefCell<FrontmatterRuntimeState>>) -> Self {
        Self { state }
    }
}

impl BlockRenderer for FrontmatterBlockRenderer {
    type Spec = FrontmatterSpec;

    fn measure_leaf(
        &self,
        context: BlockLeafMeasureContext<'_, FrontmatterData>,
        _window: &Window,
    ) -> Size {
        let block_id = context.block_id();
        let data = context.data();
        let width = context.max_width().max(160.0);
        let zoom = context.zoom();

        let (collapsed, view_mode, parsed) = {
            let mut runtime = self.state.borrow_mut();
            let collapsed = runtime.is_collapsed(block_id);
            let view_mode = runtime.card_view(block_id);
            let parsed = runtime.parsed(data.format, &data.source);
            (collapsed, view_mode, parsed)
        };

        let header_h = pt_to_px(CARD_HEADER_HEIGHT_PT, zoom);
        if collapsed {
            return Size::new(width, header_h + 2.0);
        }

        let body_h = match view_mode {
            FrontmatterCardView::Fields => match parsed.as_ref() {
                Ok(entries) => measure_fields_height(entries, width, zoom),
                Err(error) => measure_error_fields_height(&data.source, error, width, zoom),
            },
            FrontmatterCardView::Source => {
                let editor_h = measure_source_editor_height(&data.source, zoom);
                let pad = pt_to_px(16.0, zoom);
                let error_h = if parsed.is_err() {
                    pt_to_px(ERROR_BANNER_HEIGHT_PT + 6.0, zoom)
                } else {
                    0.0
                };
                pad + editor_h + error_h
            }
        };

        Size::new(width, (header_h + body_h + 3.0).max(header_h + 2.0))
    }

    fn render(
        &self,
        context: BlockRenderContext<'_, FrontmatterData>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        let block_id = context.block_id();
        let data = context.data();
        let zoom = context.zoom();
        let theme = context.theme();

        let (collapsed, view_mode, copied, parsed, parent_view, policy) = {
            let mut runtime = self.state.borrow_mut();
            let collapsed = runtime.is_collapsed(block_id);
            let view_mode = runtime.card_view(block_id);
            let copied = runtime.copied_block == Some(block_id);
            let parsed = runtime.parsed(data.format, &data.source);
            let parent = runtime.parent_view.clone();
            let policy = parent
                .upgrade()
                .map(|view| view.read(cx).policy())
                .unwrap_or_else(InteractionPolicy::viewer);
            (collapsed, view_mode, copied, parsed, parent, policy)
        };

        let header = build_header_bar(
            block_id,
            data,
            collapsed,
            view_mode,
            copied,
            parsed.as_ref(),
            policy,
            zoom,
            theme,
            Rc::clone(&self.state),
            parent_view.clone(),
        );

        let editing_source = !collapsed && view_mode == FrontmatterCardView::Source;
        let border_color = if editing_source {
            theme.ui.input_focus_border
        } else {
            theme.ui.card_border
        };

        let mut card = div()
            .id(("frontmatter-card", block_id.0))
            .size_full()
            .overflow_hidden()
            .rounded(px(pt_to_px(theme.ui.card_radius, zoom)))
            .border_1()
            .border_color(border_color)
            .bg(theme.ui.card_background)
            .font_family(theme.ui.font_family.clone())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .child(header);

        if !collapsed {
            match view_mode {
                FrontmatterCardView::Fields => {
                    let body = match parsed.as_ref() {
                        Ok(entries) => build_fields_body(
                            block_id,
                            entries,
                            policy.editing.enabled,
                            zoom,
                            theme,
                            parent_view,
                        ),
                        Err(error) => build_error_fields_body(
                            block_id,
                            &data.source,
                            error,
                            policy.editing.enabled,
                            zoom,
                            theme,
                            parent_view,
                        ),
                    };
                    card = card.child(body);
                }
                FrontmatterCardView::Source => {
                    let (editor_entity, newly_created) = {
                        let mut runtime = self.state.borrow_mut();
                        if let Some(existing) = runtime.editors.get(&block_id).cloned() {
                            (existing, false)
                        } else {
                            let format = data.format;
                            let initial_source = data.source.clone();
                            let initial_theme = theme.clone();
                            let editable = policy.editing.enabled;
                            let parent_for_editor = parent_view.clone();
                            let entity = cx.new(|editor_cx| {
                                FrontmatterSourceEditor::new(
                                    block_id,
                                    format,
                                    &initial_source,
                                    &initial_theme,
                                    editable,
                                    zoom,
                                    parent_for_editor,
                                    editor_cx,
                                )
                            });
                            runtime.editors.insert(block_id, entity.clone());
                            (entity, true)
                        }
                    };

                    editor_entity.update(cx, |editor, editor_cx| {
                        editor.sync(
                            data.format,
                            &data.source,
                            theme,
                            policy.editing.enabled,
                            zoom,
                            editor_cx,
                        );
                        if newly_created && policy.editing.enabled {
                            editor.focus_editor(window, editor_cx);
                        }
                    });

                    let editor_h = measure_source_editor_height(&data.source, zoom);
                    let mut source_wrap = div()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .p(px(pt_to_px(8.0, zoom)))
                        .flex()
                        .flex_col()
                        .gap(px(pt_to_px(6.0, zoom)))
                        .child(
                            div()
                                .w_full()
                                .h(px(editor_h))
                                .rounded(px(pt_to_px(
                                    (theme.ui.control_radius - 1.0).max(2.0),
                                    zoom,
                                )))
                                .border_1()
                                .border_color(theme.ui.input_border)
                                .bg(theme.ui.input_background)
                                .overflow_hidden()
                                .child(editor_entity),
                        );

                    if let Err(error) = parsed.as_ref() {
                        source_wrap = source_wrap.child(build_error_banner(error, zoom, theme));
                    }

                    card = card.child(source_wrap);
                }
            }
        }

        Some(CustomRenderOutput::Element(card.into_any_element()))
    }
}

#[allow(clippy::too_many_arguments)]
fn build_header_bar(
    block_id: BlockId,
    data: &FrontmatterData,
    collapsed: bool,
    view_mode: FrontmatterCardView,
    copied: bool,
    parsed: &Result<Vec<FrontmatterEntry>, FrontmatterParseError>,
    policy: InteractionPolicy,
    zoom: f32,
    theme: &RichTheme,
    state: Rc<RefCell<FrontmatterRuntimeState>>,
    parent_view: WeakEntity<RichDocumentView>,
) -> AnyElement {
    let header_h = pt_to_px(CARD_HEADER_HEIGHT_PT, zoom);
    let control_h = pt_to_px(CONTROL_HEIGHT_PT, zoom);
    let icon_size = pt_to_px(10.5, zoom);
    let toggle_parent = parent_view.clone();

    let chevron = if collapsed {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };

    let mut left_trigger = div()
        .id(("frontmatter-toggle", block_id.0))
        .flex()
        .items_center()
        .gap(px(pt_to_px(5.0, zoom)))
        .py(px(pt_to_px(2.0, zoom)))
        .pr(px(pt_to_px(6.0, zoom)))
        .cursor_pointer()
        .on_click(move |_event, _window, cx| {
            if let Some(view) = toggle_parent.upgrade() {
                view.update(cx, |view, view_cx| {
                    view.dispatch_extension_command(
                        SetFrontmatterCardState {
                            block_id,
                            collapsed: Some(!collapsed),
                            view: None,
                        },
                        view_cx,
                    );
                });
            }
        })
        .child(
            Icon::new(chevron)
                .size(px(icon_size))
                .text_color(theme.canvas.muted_text),
        )
        .child(
            div()
                .text_size(px(pt_to_px(8.5, zoom)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.canvas.muted_text)
                .child("Properties"),
        )
        .child(
            div()
                .px(px(pt_to_px(4.5, zoom)))
                .py(px(pt_to_px(0.5, zoom)))
                .rounded(px(pt_to_px(3.0, zoom)))
                .border_1()
                .border_color(theme.ui.control_border)
                .bg(theme.ui.control_background)
                .font_family(theme.ui.mono_font_family.clone())
                .text_size(px(pt_to_px(7.2, zoom)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.ui.control_foreground)
                .child(data.format.label()),
        );

    match parsed {
        Ok(entries) => {
            let count = count_frontmatter_fields(entries);
            left_trigger = left_trigger.child(
                div()
                    .text_size(px(pt_to_px(8.0, zoom)))
                    .text_color(theme.canvas.muted_text)
                    .child(count.to_string()),
            );
        }
        Err(_) => {
            left_trigger = left_trigger.child(
                div()
                    .px(px(pt_to_px(5.0, zoom)))
                    .py(px(pt_to_px(0.5, zoom)))
                    .rounded(px(pt_to_px(theme.ui.pill_radius, zoom)))
                    .border_1()
                    .border_color(theme.ui.danger_border)
                    .bg(theme.ui.danger_background)
                    .text_size(px(pt_to_px(7.5, zoom)))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.ui.danger_foreground)
                    .child("Error"),
            );
        }
    }

    let make_tab = |id_prefix: &'static str,
                    label: &'static str,
                    target: FrontmatterCardView,
                    selected: bool,
                    position: usize| {
        let active_bg = theme.ui.control_active_background;
        let active_fg = theme.ui.control_active_foreground;
        let hover_bg = theme.ui.control_hover_background;
        let tab_parent = parent_view.clone();
        gpui_kit::base::Tab::new((id_prefix, block_id.0))
            .selected(selected)
            .set_position(position, 2)
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(pt_to_px(6.0, zoom)))
            .rounded(px(pt_to_px((theme.ui.control_radius - 1.5).max(2.0), zoom)))
            .text_size(px(pt_to_px(8.0, zoom)))
            .text_color(theme.ui.control_foreground)
            .cursor_pointer()
            .styles(move |styles| {
                styles.selected(move |style| style.bg(active_bg).text_color(active_fg))
            })
            .hover(move |style| if selected { style } else { style.bg(hover_bg) })
            .on_click(move |_event, _window, cx| {
                if let Some(view) = tab_parent.upgrade() {
                    view.update(cx, |view, view_cx| {
                        view.dispatch_extension_command(
                            SetFrontmatterCardState {
                                block_id,
                                collapsed: Some(false),
                                view: Some(target),
                            },
                            view_cx,
                        );
                    });
                }
            })
            .child(label)
    };

    let mut actions = div().flex().items_center().gap(px(pt_to_px(4.0, zoom)));

    if policy.editing.enabled || policy.can_copy_code() {
        actions = actions.child(
            gpui_kit::base::Tabs::new(("frontmatter-view-tabs", block_id.0))
                .h(px(control_h))
                .flex()
                .items_center()
                .gap(px(pt_to_px(1.5, zoom)))
                .p(px(pt_to_px(1.5, zoom)))
                .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
                .border_1()
                .border_color(theme.ui.control_border)
                .bg(theme.ui.control_background)
                .child(make_tab(
                    "frontmatter-tab-fields",
                    "Fields",
                    FrontmatterCardView::Fields,
                    !collapsed && view_mode == FrontmatterCardView::Fields,
                    1,
                ))
                .child(make_tab(
                    "frontmatter-tab-source",
                    "Source",
                    FrontmatterCardView::Source,
                    !collapsed && view_mode == FrontmatterCardView::Source,
                    2,
                )),
        );
    }

    if policy.can_copy_code() {
        let copy_payload = data.to_delimited_markdown();
        let copy_state = Rc::clone(&state);
        let copy_parent = parent_view;
        let hover_bg = theme.ui.control_hover_background;
        let copy_icon = if copied {
            IconName::Check
        } else {
            IconName::Copy
        };
        let copy_fg = if copied {
            theme.ui.control_active_foreground
        } else {
            theme.ui.control_foreground
        };
        let copy_border = if copied {
            theme.ui.control_active_border
        } else {
            theme.ui.control_border
        };
        let copy_bg = if copied {
            theme.ui.control_active_background
        } else {
            theme.ui.control_background
        };
        actions = actions.child(
            div()
                .id(("frontmatter-copy", block_id.0))
                .size(px(control_h))
                .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
                .border_1()
                .border_color(copy_border)
                .bg(copy_bg)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| if copied { style } else { style.bg(hover_bg) })
                .on_click(move |_event, _window, cx| {
                    trigger_copy_frontmatter(
                        block_id,
                        &copy_payload,
                        &copy_state,
                        &copy_parent,
                        cx,
                    );
                })
                .child(Icon::new(copy_icon).size(px(icon_size)).text_color(copy_fg)),
        );
    }

    div()
        .w_full()
        .h(px(header_h))
        .flex_none()
        .pl(px(pt_to_px(CARD_PAD_X_PT - 2.0, zoom)))
        .pr(px(pt_to_px(6.0, zoom)))
        .flex()
        .items_center()
        .justify_between()
        .when(!collapsed, |bar| {
            bar.border_b_1().border_color(theme.ui.separator)
        })
        .child(left_trigger)
        .child(actions)
        .into_any_element()
}

fn measure_source_editor_height(source: &str, zoom: f32) -> f32 {
    let line_count = source.split('\n').count().max(1);
    let raw_pt = line_count as f32 * SOURCE_EDITOR_LINE_HEIGHT_PT + 22.0;
    pt_to_px(
        raw_pt.clamp(SOURCE_EDITOR_MIN_HEIGHT_PT, SOURCE_EDITOR_MAX_HEIGHT_PT),
        zoom,
    )
}

fn trigger_copy_frontmatter(
    block_id: BlockId,
    payload: &str,
    state: &Rc<RefCell<FrontmatterRuntimeState>>,
    parent_view: &WeakEntity<RichDocumentView>,
    cx: &mut App,
) {
    cx.write_to_clipboard(ClipboardItem::new_string(payload.to_owned()));
    let state_weak = Rc::downgrade(state);
    let parent_weak = parent_view.clone();
    let reset_task = cx.spawn(async move |async_app: &mut AsyncApp| {
        async_app
            .background_executor()
            .timer(COPY_FEEDBACK_DURATION)
            .await;
        async_app.update(|cx| {
            if let Some(state_rc) = state_weak.upgrade() {
                let mut runtime = state_rc.borrow_mut();
                if runtime.copied_block == Some(block_id) {
                    runtime.copied_block = None;
                    runtime.copy_reset_task = None;
                }
            }
            if let Some(view) = parent_weak.upgrade() {
                view.update(cx, |_view, view_cx| view_cx.notify());
            }
        });
    });
    {
        let mut runtime = state.borrow_mut();
        runtime.copied_block = Some(block_id);
        runtime.copy_reset_task = Some(reset_task);
    }
    if let Some(view) = parent_view.upgrade() {
        view.update(cx, |_view, view_cx| view_cx.notify());
    }
}
