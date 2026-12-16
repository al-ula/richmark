//! Platform color-glyph rendering shared by document text and editor UI.

use gpui_kit::{
    AnyElement, Corners, IntoElement, ParentElement, RenderImage, SharedString, Styled, TextRun,
    Window, canvas, div, px,
};
use std::sync::Arc;

mod colrv1;

/// Starts background COLRv1 font discovery on Linux so paint never blocks on `fc-match` or disk I/O.
pub(crate) fn warm_colrv1_async() {
    colrv1::warm_async();
}

/// Rasterizes a COLRv1 emoji `glyph_id` on Linux when the system emoji font is already loaded.
pub(crate) fn rasterize_colrv1_glyph_id(glyph_id: u32, size_px: u32) -> Option<Arc<RenderImage>> {
    colrv1::rasterize_glyph_id_nonblocking(glyph_id, size_px)
}

/// Renders an emoji string inside GPUI overlay UI (picker tiles and completion rows), using the
/// Linux COLRv1 rasterizer when active and falling back to native text shaping everywhere else.
pub(crate) fn render_emoji_element(
    emoji: &str,
    size_px: f32,
    font_family: &SharedString,
    window: &Window,
) -> AnyElement {
    if colrv1::is_available_nonblocking() {
        let target_px = (size_px * window.scale_factor()).round().max(12.0) as u32;
        let glyph_id = colrv1::lookup_single_codepoint_glyph_id_nonblocking(emoji).or_else(|| {
            let run = TextRun {
                len: emoji.len(),
                font: gpui_kit::font(font_family.clone()),
                color: gpui_kit::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(
                SharedString::from(emoji.to_owned()),
                px(size_px),
                &[run],
                None,
            );
            shaped
                .runs
                .iter()
                .flat_map(|shaped_run| shaped_run.glyphs.iter())
                .find(|glyph| glyph.is_emoji)
                .map(|glyph| glyph.id.0)
        });
        if let Some(gid) = glyph_id
            && let Some(image) = colrv1::rasterize_glyph_id_nonblocking(gid, target_px)
        {
            return canvas(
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
                        eprintln!("rich-gpui: failed to paint emoji image: {error}");
                    }
                },
            )
            .w(px(size_px))
            .h(px(size_px))
            .flex_shrink_0()
            .into_any_element();
        }
    }

    div()
        .text_size(px(size_px))
        .line_height(px(size_px * 1.15))
        .child(emoji.to_owned())
        .into_any_element()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::colrv1;

    #[test]
    fn colrv1_rasterizer_renders_rocket_when_colrv1_font_present() {
        if colrv1::is_available() {
            let gid = colrv1::lookup_single_codepoint_glyph_id("🚀");
            assert!(gid.is_some());
            if let Some(glyph_id) = gid {
                let image = colrv1::rasterize_glyph_id(glyph_id, 32);
                assert!(image.is_some());
                if let Some(rendered) = image {
                    let bytes = rendered.as_bytes(0).unwrap_or(&[]);
                    assert!(bytes.iter().any(|&byte| byte != 0));
                }
            }
        }
    }
}
