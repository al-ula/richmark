use super::*;
use crate::gpui::asset::LoadedAsset;
use gpui_kit::{Corners, canvas};
use std::sync::Arc;

pub(super) const DETAIL_CARD_WIDTH_PX: f32 = 220.0;
const DETAIL_IMAGE_MAX_WIDTH_PX: f32 = 192.0;
const DETAIL_IMAGE_MAX_HEIGHT_PX: f32 = 104.0;

pub(super) fn build_detail_card(
    detail: &CompletionDetail,
    theme: &RichTheme,
    view: &Entity<RichDocumentView>,
    cx: &mut App,
) -> AnyElement {
    let pad_xs = theme.ui.spacing_xs;
    let pad_sm = theme.ui.spacing_sm;
    let text_xs = theme.ui.text_xs;
    let text_sm = theme.ui.text_sm;

    let mut detail_card = div()
        .w(px(DETAIL_CARD_WIDTH_PX))
        .p(px((pad_sm * 1.25).max(8.0)))
        .font_family(theme.ui.font_family.clone())
        .rounded(px(theme.ui.popover_radius))
        .bg(theme.ui.popover_background)
        .border_1()
        .border_color(theme.ui.popover_border)
        .shadow(theme.ui.popover_shadow.clone())
        .flex()
        .flex_col()
        .gap(px((pad_xs * 1.25).max(4.0)))
        .child(
            div()
                .text_size(px(text_sm))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.canvas.text)
                .child(detail.title.clone()),
        )
        .child(
            div()
                .text_size(px(text_xs))
                .text_color(theme.canvas.muted_text)
                .child(detail.description.clone()),
        );

    if let Some(asset_id) = &detail.image {
        let loaded = view.update(cx, |doc_view, view_cx| {
            doc_view.resolve_or_request_image(asset_id, view_cx)
        });
        detail_card = detail_card.child(build_detail_image_preview(loaded, theme));
    }

    if let Some(preview) = &detail.preview {
        detail_card = detail_card.child(
            div()
                .p(px((pad_sm * 0.875).max(6.0)))
                .rounded(px(theme.ui.card_radius))
                .bg(theme.ui.card_background)
                .border_1()
                .border_color(theme.ui.card_border)
                .text_size(px(text_xs))
                .text_color(theme.canvas.text)
                .child(preview.clone()),
        );
    }

    detail_card.into_any_element()
}

fn build_detail_image_preview(loaded: Option<LoadedAsset>, theme: &RichTheme) -> AnyElement {
    let ui = &theme.ui;
    match loaded {
        Some(LoadedAsset::Ready(render_image)) => {
            let native = render_image.size(0);
            let width_px = native.width.0.max(0) as u32;
            let height_px = native.height.0.max(0) as u32;
            let raw_w = (width_px as f32).max(1.0);
            let raw_h = (height_px as f32).max(1.0);
            let scale = (DETAIL_IMAGE_MAX_WIDTH_PX / raw_w)
                .min(DETAIL_IMAGE_MAX_HEIGHT_PX / raw_h)
                .min(1.0);
            let display_w = (raw_w * scale).max(24.0);
            let display_h = (raw_h * scale).max(24.0);
            let paint_image = Arc::clone(&render_image);
            let thumb = canvas(
                |_bounds, _window, _cx| (),
                move |bounds, (), window, _cx| {
                    if let Err(error) = window.paint_image(
                        bounds,
                        bounds,
                        Corners::all(px(4.0)),
                        Arc::clone(&paint_image),
                        0,
                        false,
                    ) {
                        eprintln!("gpui-rich: failed to paint completion image preview: {error}");
                    }
                },
            )
            .w(px(display_w))
            .h(px(display_h));

            let mut card = div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .p(px(6.0))
                .rounded(px(ui.card_radius))
                .bg(ui.card_background)
                .border_1()
                .border_color(ui.card_border)
                .child(thumb);
            if width_px > 0 && height_px > 0 {
                card = card.child(
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .text_size(px(ui.text_xs))
                        .text_color(theme.canvas.muted_text)
                        .child(format!("{width_px} × {height_px}")),
                );
            }
            card.into_any_element()
        }
        Some(LoadedAsset::Loading) => div()
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(ui.card_radius))
            .bg(ui.card_background)
            .text_size(px(ui.text_xs))
            .text_color(theme.canvas.muted_text)
            .child("Loading…")
            .into_any_element(),
        Some(LoadedAsset::Failed(_)) | None => div()
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(ui.card_radius))
            .bg(ui.danger_background)
            .text_size(px(ui.text_xs))
            .text_color(ui.danger_foreground)
            .child("Preview unavailable")
            .into_any_element(),
    }
}
