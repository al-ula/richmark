//! Structured key/value fields view, parse-error banner, and layout height measurement.

use super::CARD_PAD_X_PT;
use crate::frontmatter::FrontmatterCardView;
use crate::frontmatter::extension::SetFrontmatterCardState;
use crate::frontmatter::parse::{FrontmatterEntry, FrontmatterParseError, FrontmatterValue};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, FontWeight, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, Styled as _, WeakEntity, div, px,
};
use gpui_rich::gpui::theme::RichTheme;
use gpui_rich::gpui::view::RichDocumentView;
use gpui_rich::layout::geometry::pt_to_px;
use gpui_rich::model::block::BlockId;

const CARD_BODY_PAD_TOP_PT: f32 = 5.0;
const CARD_BODY_PAD_BOTTOM_PT: f32 = 8.0;
const FIELD_ROW_HEIGHT_PT: f32 = 22.0;
const FIELD_LINE_HEIGHT_PT: f32 = 14.0;
const SECTION_HEADER_HEIGHT_PT: f32 = 20.0;
const KEY_COL_WIDTH_PT: f32 = 104.0;
const KEY_VAL_GAP_PT: f32 = 10.0;
const PILL_HEIGHT_PT: f32 = 18.0;
const PILL_GAP_PT: f32 = 4.0;
pub(super) const ERROR_BANNER_HEIGHT_PT: f32 = 28.0;
const RAW_FALLBACK_MAX_LINES: usize = 6;
const RAW_FALLBACK_LINE_HEIGHT_PT: f32 = 13.5;

pub(super) fn build_fields_body(
    block_id: BlockId,
    entries: &[FrontmatterEntry],
    can_edit: bool,
    zoom: f32,
    theme: &RichTheme,
    parent_view: WeakEntity<RichDocumentView>,
) -> AnyElement {
    let mut container = div()
        .id(("frontmatter-fields-body", block_id.0))
        .w_full()
        .flex_1()
        .min_h_0()
        .px(px(pt_to_px(CARD_PAD_X_PT, zoom)))
        .pt(px(pt_to_px(CARD_BODY_PAD_TOP_PT, zoom)))
        .pb(px(pt_to_px(CARD_BODY_PAD_BOTTOM_PT, zoom)))
        .flex()
        .flex_col();

    if can_edit {
        container = container.on_mouse_down(MouseButton::Left, move |event, _window, cx| {
            if event.click_count >= 2
                && let Some(view) = parent_view.upgrade()
            {
                view.update(cx, |view, view_cx| {
                    view.dispatch_extension_command(
                        SetFrontmatterCardState {
                            block_id,
                            collapsed: Some(false),
                            view: Some(FrontmatterCardView::Source),
                        },
                        view_cx,
                    );
                });
            }
            cx.stop_propagation();
        });
    }

    if entries.is_empty() {
        container = container.child(
            div()
                .py(px(pt_to_px(4.0, zoom)))
                .text_size(px(pt_to_px(8.8, zoom)))
                .text_color(theme.canvas.muted_text)
                .child("No properties"),
        );
        return container.into_any_element();
    }

    let mut row_index = 0usize;
    let divider_color = theme.ui.separator.alpha(0.55);
    for entry in entries {
        match &entry.value {
            FrontmatterValue::Map(children) if !children.is_empty() => {
                container = container.child(build_section_header(
                    &entry.key,
                    row_index > 0,
                    divider_color,
                    zoom,
                    theme,
                ));
                row_index += 1;
                for (child_idx, child) in children.iter().enumerate() {
                    container = container.child(build_field_row(
                        &child.key,
                        &child.value,
                        true,
                        child_idx > 0,
                        divider_color,
                        zoom,
                        theme,
                    ));
                    row_index += 1;
                }
            }
            _ => {
                container = container.child(build_field_row(
                    &entry.key,
                    &entry.value,
                    false,
                    row_index > 0,
                    divider_color,
                    zoom,
                    theme,
                ));
                row_index += 1;
            }
        }
    }

    container.into_any_element()
}

fn build_section_header(
    key: &str,
    with_divider: bool,
    divider_color: Hsla,
    zoom: f32,
    theme: &RichTheme,
) -> AnyElement {
    div()
        .w_full()
        .pt(px(pt_to_px(5.0, zoom)))
        .pb(px(pt_to_px(2.0, zoom)))
        .when(with_divider, |row| {
            row.mt(px(pt_to_px(2.0, zoom)))
                .border_t_1()
                .border_color(divider_color)
        })
        .text_size(px(pt_to_px(8.5, zoom)))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.canvas.muted_text)
        .child(SharedString::from(key.to_owned()))
        .into_any_element()
}

fn build_field_row(
    key: &str,
    value: &FrontmatterValue,
    nested: bool,
    with_divider: bool,
    divider_color: Hsla,
    zoom: f32,
    theme: &RichTheme,
) -> AnyElement {
    let key_width = pt_to_px(KEY_COL_WIDTH_PT, zoom);
    let indent = if nested { pt_to_px(10.0, zoom) } else { 0.0 };

    div()
        .w_full()
        .pl(px(indent))
        .py(px(pt_to_px(3.5, zoom)))
        .when(with_divider, |row| {
            row.border_t_1().border_color(divider_color)
        })
        .flex()
        .items_start()
        .gap(px(pt_to_px(KEY_VAL_GAP_PT, zoom)))
        .child(
            div()
                .w(px((key_width - indent).max(48.0)))
                .flex_none()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(pt_to_px(8.8, zoom)))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.canvas.muted_text)
                .child(SharedString::from(key.to_owned())),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(render_value(value, zoom, theme)),
        )
        .into_any_element()
}

fn render_value(value: &FrontmatterValue, zoom: f32, theme: &RichTheme) -> AnyElement {
    match value {
        FrontmatterValue::String(text) => div()
            .text_size(px(pt_to_px(9.2, zoom)))
            .line_height(px(pt_to_px(FIELD_LINE_HEIGHT_PT, zoom)))
            .text_color(theme.canvas.text)
            .child(SharedString::from(text.clone()))
            .into_any_element(),
        FrontmatterValue::Number(text) | FrontmatterValue::Date(text) => div()
            .font_family(theme.ui.mono_font_family.clone())
            .text_size(px(pt_to_px(8.6, zoom)))
            .line_height(px(pt_to_px(FIELD_LINE_HEIGHT_PT, zoom)))
            .text_color(theme.canvas.text)
            .child(SharedString::from(text.clone()))
            .into_any_element(),
        FrontmatterValue::Bool(flag) => {
            let box_size = pt_to_px(10.5, zoom);
            let check_box = div()
                .size(px(box_size))
                .rounded(px(pt_to_px(2.5, zoom)))
                .border_1()
                .border_color(if *flag {
                    theme.ui.primary_background
                } else {
                    theme.ui.control_border
                })
                .bg(if *flag {
                    theme.ui.primary_background
                } else {
                    theme.ui.control_background
                })
                .flex()
                .items_center()
                .justify_center()
                .when(*flag, |element| {
                    element.child(
                        Icon::new(IconName::Check)
                            .size(px(pt_to_px(7.5, zoom)))
                            .text_color(theme.ui.primary_foreground),
                    )
                });
            div()
                .flex()
                .items_center()
                .gap(px(pt_to_px(4.5, zoom)))
                .child(check_box)
                .child(
                    div()
                        .font_family(theme.ui.mono_font_family.clone())
                        .text_size(px(pt_to_px(8.6, zoom)))
                        .text_color(theme.canvas.text)
                        .child(if *flag { "true" } else { "false" }),
                )
                .into_any_element()
        }
        FrontmatterValue::Null => div()
            .text_size(px(pt_to_px(8.8, zoom)))
            .italic()
            .text_color(theme.canvas.muted_text)
            .child("null")
            .into_any_element(),
        FrontmatterValue::Array(items) => {
            if items.is_empty() {
                return div()
                    .text_size(px(pt_to_px(8.8, zoom)))
                    .italic()
                    .text_color(theme.canvas.muted_text)
                    .child("empty")
                    .into_any_element();
            }
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(pt_to_px(PILL_GAP_PT, zoom)));
            for item in items {
                row = row.child(
                    div()
                        .px(px(pt_to_px(6.5, zoom)))
                        .py(px(pt_to_px(1.0, zoom)))
                        .rounded(px(pt_to_px(theme.ui.pill_radius, zoom)))
                        .border_1()
                        .border_color(theme.ui.control_border)
                        .bg(theme.ui.control_background)
                        .text_size(px(pt_to_px(8.4, zoom)))
                        .text_color(theme.ui.control_foreground)
                        .child(SharedString::from(format_compact_value(item))),
                );
            }
            row.into_any_element()
        }
        FrontmatterValue::Map(entries) => {
            if entries.is_empty() {
                return div()
                    .text_size(px(pt_to_px(8.8, zoom)))
                    .italic()
                    .text_color(theme.canvas.muted_text)
                    .child("{}")
                    .into_any_element();
            }
            let summary = entries
                .iter()
                .map(|entry| format!("{}: {}", entry.key, format_compact_value(&entry.value)))
                .collect::<Vec<_>>()
                .join(", ");
            div()
                .font_family(theme.ui.mono_font_family.clone())
                .text_size(px(pt_to_px(8.4, zoom)))
                .line_height(px(pt_to_px(FIELD_LINE_HEIGHT_PT, zoom)))
                .text_color(theme.canvas.text)
                .child(SharedString::from(summary))
                .into_any_element()
        }
    }
}

pub(super) fn build_error_fields_body(
    block_id: BlockId,
    source: &str,
    error: &FrontmatterParseError,
    can_edit: bool,
    zoom: f32,
    theme: &RichTheme,
    parent_view: WeakEntity<RichDocumentView>,
) -> AnyElement {
    let preview_lines: Vec<&str> = source.lines().take(RAW_FALLBACK_MAX_LINES).collect();
    let preview_text = if source.lines().count() > RAW_FALLBACK_MAX_LINES {
        format!("{}\n…", preview_lines.join("\n"))
    } else {
        preview_lines.join("\n")
    };

    let mut container = div()
        .id(("frontmatter-error-body", block_id.0))
        .w_full()
        .p(px(pt_to_px(8.0, zoom)))
        .flex()
        .flex_col()
        .gap(px(pt_to_px(6.0, zoom)))
        .child(build_error_banner(error, zoom, theme));

    if !preview_text.is_empty() {
        container = container.child(
            div()
                .w_full()
                .px(px(pt_to_px(8.0, zoom)))
                .py(px(pt_to_px(6.0, zoom)))
                .rounded(px(pt_to_px((theme.ui.control_radius - 1.0).max(2.0), zoom)))
                .border_1()
                .border_color(theme.ui.card_border)
                .bg(theme.ui.input_background)
                .font_family(theme.ui.mono_font_family.clone())
                .text_size(px(pt_to_px(8.5, zoom)))
                .line_height(px(pt_to_px(RAW_FALLBACK_LINE_HEIGHT_PT, zoom)))
                .text_color(theme.canvas.muted_text)
                .child(SharedString::from(preview_text)),
        );
    }

    if can_edit {
        container = container.cursor_pointer().on_mouse_down(
            MouseButton::Left,
            move |event, _window, cx| {
                if event.click_count >= 2
                    && let Some(view) = parent_view.upgrade()
                {
                    view.update(cx, |view, view_cx| {
                        view.dispatch_extension_command(
                            SetFrontmatterCardState {
                                block_id,
                                collapsed: Some(false),
                                view: Some(FrontmatterCardView::Source),
                            },
                            view_cx,
                        );
                    });
                }
                cx.stop_propagation();
            },
        );
    }

    container.into_any_element()
}

pub(super) fn build_error_banner(
    error: &FrontmatterParseError,
    zoom: f32,
    theme: &RichTheme,
) -> AnyElement {
    div()
        .w_full()
        .px(px(pt_to_px(8.0, zoom)))
        .py(px(pt_to_px(5.0, zoom)))
        .rounded(px(pt_to_px((theme.ui.control_radius - 1.0).max(2.0), zoom)))
        .border_1()
        .border_color(theme.ui.danger_border)
        .bg(theme.ui.danger_background)
        .flex()
        .items_center()
        .gap(px(pt_to_px(6.0, zoom)))
        .child(
            Icon::new(IconName::TriangleAlert)
                .size(px(pt_to_px(10.5, zoom)))
                .text_color(theme.ui.danger_foreground),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(pt_to_px(8.5, zoom)))
                .text_color(theme.ui.danger_foreground)
                .child(SharedString::from(error.to_string())),
        )
        .into_any_element()
}

fn format_compact_value(value: &FrontmatterValue) -> String {
    match value {
        FrontmatterValue::String(text)
        | FrontmatterValue::Number(text)
        | FrontmatterValue::Date(text) => text.clone(),
        FrontmatterValue::Bool(flag) => flag.to_string(),
        FrontmatterValue::Null => "null".to_owned(),
        FrontmatterValue::Array(items) => {
            let joined = items
                .iter()
                .map(format_compact_value)
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{joined}]")
        }
        FrontmatterValue::Map(entries) => {
            let joined = entries
                .iter()
                .map(|entry| format!("{}: {}", entry.key, format_compact_value(&entry.value)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{joined}}}")
        }
    }
}

pub(super) fn measure_fields_height(entries: &[FrontmatterEntry], width: f32, zoom: f32) -> f32 {
    let pad = pt_to_px(CARD_BODY_PAD_TOP_PT + CARD_BODY_PAD_BOTTOM_PT, zoom);
    if entries.is_empty() {
        return pad + pt_to_px(FIELD_ROW_HEIGHT_PT, zoom);
    }

    let value_width = (width
        - pt_to_px(
            2.0 * CARD_PAD_X_PT + KEY_COL_WIDTH_PT + KEY_VAL_GAP_PT,
            zoom,
        ))
    .max(80.0);

    let mut total = pad;
    let mut row_count = 0usize;
    for entry in entries {
        match &entry.value {
            FrontmatterValue::Map(children) if !children.is_empty() => {
                total += pt_to_px(SECTION_HEADER_HEIGHT_PT, zoom);
                if row_count > 0 {
                    total += pt_to_px(2.0, zoom) + 1.0;
                }
                row_count += 1;
                for (child_idx, child) in children.iter().enumerate() {
                    total += measure_value_row_height(&child.value, value_width, zoom);
                    if child_idx > 0 {
                        total += 1.0;
                    }
                    row_count += 1;
                }
            }
            _ => {
                total += measure_value_row_height(&entry.value, value_width, zoom);
                if row_count > 0 {
                    total += 1.0;
                }
                row_count += 1;
            }
        }
    }
    total
}

fn measure_value_row_height(value: &FrontmatterValue, value_width: f32, zoom: f32) -> f32 {
    let base_row = pt_to_px(FIELD_ROW_HEIGHT_PT, zoom);
    let vertical_pad = pt_to_px(7.0, zoom);
    let line_h = pt_to_px(FIELD_LINE_HEIGHT_PT, zoom);

    match value {
        FrontmatterValue::Array(items) if !items.is_empty() => {
            let char_w = pt_to_px(5.4, zoom);
            let pill_pad = pt_to_px(15.0, zoom);
            let gap = pt_to_px(PILL_GAP_PT, zoom);
            let mut rows = 1usize;
            let mut cursor_x = 0.0f32;
            for item in items {
                let text = format_compact_value(item);
                let pill_w = (text.chars().count() as f32 * char_w + pill_pad).min(value_width);
                if cursor_x > 0.0 && cursor_x + gap + pill_w > value_width {
                    rows += 1;
                    cursor_x = pill_w;
                } else {
                    if cursor_x > 0.0 {
                        cursor_x += gap;
                    }
                    cursor_x += pill_w;
                }
            }
            let pill_h = pt_to_px(PILL_HEIGHT_PT, zoom);
            let content_h = rows as f32 * pill_h + rows.saturating_sub(1) as f32 * gap;
            (content_h + vertical_pad).max(base_row)
        }
        FrontmatterValue::String(text) => {
            let lines = estimate_wrapped_lines(text, value_width, pt_to_px(5.5, zoom));
            (lines as f32 * line_h + vertical_pad).max(base_row)
        }
        FrontmatterValue::Map(entries) if !entries.is_empty() => {
            let summary = entries
                .iter()
                .map(|entry| format!("{}: {}", entry.key, format_compact_value(&entry.value)))
                .collect::<Vec<_>>()
                .join(", ");
            let lines = estimate_wrapped_lines(&summary, value_width, pt_to_px(5.4, zoom));
            (lines as f32 * line_h + vertical_pad).max(base_row)
        }
        _ => base_row,
    }
}

fn estimate_wrapped_lines(text: &str, max_width: f32, char_width: f32) -> usize {
    let chars_per_line = (max_width / char_width.max(1.0)).floor().max(1.0) as usize;
    text.split('\n')
        .map(|line| {
            let count = line.chars().count();
            if count == 0 {
                1
            } else {
                count.div_ceil(chars_per_line)
            }
        })
        .sum::<usize>()
        .max(1)
}

pub(super) fn measure_error_fields_height(
    source: &str,
    _error: &FrontmatterParseError,
    _width: f32,
    zoom: f32,
) -> f32 {
    let outer_pad = pt_to_px(16.0, zoom);
    let banner_h = pt_to_px(ERROR_BANNER_HEIGHT_PT, zoom);
    let line_count = source.lines().count();
    if line_count == 0 {
        return outer_pad + banner_h;
    }
    let displayed_lines =
        line_count.min(RAW_FALLBACK_MAX_LINES) + usize::from(line_count > RAW_FALLBACK_MAX_LINES);
    let preview_h =
        displayed_lines as f32 * pt_to_px(RAW_FALLBACK_LINE_HEIGHT_PT, zoom) + pt_to_px(14.0, zoom);
    outer_pad + banner_h + pt_to_px(6.0, zoom) + preview_h
}
