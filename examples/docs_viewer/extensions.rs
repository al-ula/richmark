use gpui_kit::{
    App, FontWeight as GpuiFontWeight, IntoElement, ParentElement, Styled, Window, div, px,
};
use gpui_rich::gpui::extension::{
    BlockChromeMeasureContext, BlockRenderContext, BlockRenderer, CustomRenderOutput,
    InlineMeasureContext, InlineRenderContext, InlineRenderer,
};
use gpui_rich::layout::geometry::{Insets, pt_to_px};
use gpui_rich::layout::shaper::InlineBoxMetrics;
use gpui_rich::model::block::{BlockSpec, block_shape};
use gpui_rich::model::decoration::{
    BlockByteRange, DecorationContext, DecorationProvider, DecorationWriter, InlineDecorationStyle,
};
use gpui_rich::model::inline::{InlineSpec, InlineVAlign};
use gpui_rich::model::style::RgbaColor;
use serde::{Deserialize, Serialize};

pub struct RustSyntaxDecorationProvider;

impl DecorationProvider for RustSyntaxDecorationProvider {
    fn collect_decorations(
        &self,
        context: &DecorationContext<'_>,
        writer: &mut DecorationWriter<'_>,
    ) {
        let Some(code) = context.block.kind().code_block_data() else {
            return;
        };
        let Some(language) = code.language.as_deref() else {
            return;
        };
        let Some(content) = context.block.kind().inline_content() else {
            return;
        };
        if !language.eq_ignore_ascii_case("rust") {
            return;
        }

        let keyword_color = RgbaColor::rgb(0xcf, 0x22, 0x2e);
        let type_color = RgbaColor::rgb(0x82, 0x50, 0xdf);
        let text = content.text.as_str();
        let mut start: Option<usize> = None;

        for (index, character) in text
            .char_indices()
            .chain(std::iter::once((text.len(), ' ')))
        {
            let is_ident = character.is_ascii_alphanumeric() || character == '_';
            match (start, is_ident) {
                (None, true) => start = Some(index),
                (Some(word_start), false) => {
                    if let Some(word) = text.get(word_start..index) {
                        if matches!(
                            word,
                            "pub" | "trait" | "type" | "fn" | "mut" | "let" | "struct" | "impl"
                        ) {
                            if let Err(error) = writer.push_inline(
                                BlockByteRange::from_usize_range(word_start..index),
                                InlineDecorationStyle::new().with_foreground(keyword_color),
                            ) {
                                eprintln!("docs_viewer: syntax decoration error: {error}");
                            }
                        } else if word
                            .chars()
                            .next()
                            .is_some_and(|first| first.is_ascii_uppercase())
                            && let Err(error) = writer.push_inline(
                                BlockByteRange::from_usize_range(word_start..index),
                                InlineDecorationStyle::new().with_foreground(type_color),
                            )
                        {
                            eprintln!("docs_viewer: syntax decoration error: {error}");
                        }
                    }
                    start = None;
                }
                _ => {}
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalloutData {
    pub title: String,
}

pub struct CalloutBlockSpec;

impl BlockSpec for CalloutBlockSpec {
    const KIND: &'static str = "callout";
    type Shape = block_shape::Container;
    type Data = CalloutData;
}

pub struct CalloutBlockRenderer;

impl BlockRenderer for CalloutBlockRenderer {
    type Spec = CalloutBlockSpec;

    fn measure_chrome(
        &self,
        context: BlockChromeMeasureContext<'_, CalloutData>,
        _window: &Window,
    ) -> Insets {
        let zoom = context.zoom();
        Insets::new(
            pt_to_px(26.0, zoom),
            pt_to_px(12.0, zoom),
            pt_to_px(10.0, zoom),
            pt_to_px(14.0, zoom),
        )
    }

    fn render(
        &self,
        context: BlockRenderContext<'_, CalloutData>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        let theme = context.theme();
        let zoom = context.zoom();

        let element = div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(pt_to_px(12.0, zoom)))
            .pt(px(pt_to_px(7.0, zoom)))
            .rounded(px(pt_to_px(theme.ui.card_radius, zoom)))
            .bg(theme.ui.card_background)
            .border_1()
            .border_color(theme.ui.control_active_border)
            .child(
                div()
                    .font_family(theme.ui.font_family.clone())
                    .text_size(px(pt_to_px(9.5, zoom)))
                    .font_weight(GpuiFontWeight::SEMIBOLD)
                    .text_color(theme.canvas.accent)
                    .child(context.data().title.clone()),
            )
            .into_any_element();

        Some(CustomRenderOutput::Element(element))
    }

    fn plain_text(&self, data: &CalloutData) -> Option<String> {
        Some(data.title.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusBadgeData {
    pub label: String,
}

pub struct StatusBadgeSpec;

impl InlineSpec for StatusBadgeSpec {
    const KIND: &'static str = "status";
    type Data = StatusBadgeData;
}

pub struct StatusBadgeRenderer;

impl InlineRenderer for StatusBadgeRenderer {
    type Spec = StatusBadgeSpec;

    fn measure(
        &self,
        context: InlineMeasureContext<'_, StatusBadgeData>,
        _window: &Window,
    ) -> InlineBoxMetrics {
        let zoom = context.zoom();
        let font_px = pt_to_px(9.0, zoom);
        InlineBoxMetrics::new(
            (context.data().label.chars().count().max(3) as f32) * font_px * 0.62
                + pt_to_px(14.0, zoom),
            pt_to_px(16.0, zoom),
            InlineVAlign::Middle,
        )
    }

    fn render(
        &self,
        context: InlineRenderContext<'_, StatusBadgeData>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        let theme = context.theme();
        let zoom = context.zoom();
        let badge = theme.blocks.smart_chips.document;

        let element = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(theme.ui.pill_radius))
            .bg(badge.background)
            .border_1()
            .border_color(badge.border)
            .font_family(theme.ui.font_family.clone())
            .text_size(px(pt_to_px(8.5, zoom)))
            .font_weight(GpuiFontWeight::SEMIBOLD)
            .text_color(badge.text)
            .child(context.data().label.clone())
            .into_any_element();

        Some(CustomRenderOutput::Element(element))
    }

    fn plain_text(&self, data: &StatusBadgeData) -> Option<String> {
        Some(format!("[{}]", data.label))
    }
}
