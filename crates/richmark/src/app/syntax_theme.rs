//! Maps the active `gpui-kit` highlight theme onto `gpui-rich`'s [`SyntaxTheme`] and configures
//! code-editor presentation for revealed source mode.

use gpui_kit::component::Theme;
use gpui_kit::{App, Context};
use gpui_rich::gpui::extensions::syntax::SyntaxTheme;
use gpui_rich::gpui::shaper::hsla_to_rgba;
use gpui_rich::gpui::theme::RichTheme;
use gpui_rich::gpui::view::{ConfigChange, RichDocumentView, ViewConfigPatch};
use gpui_rich::layout::block::BlockChromeMetrics;
use gpui_rich::model::command::RichCommand;
use gpui_rich::model::extensions::syntax::SyntaxPalette;
use gpui_rich::model::style::{
    Edges, InlineStyle, LineHeight, NamedStyle, RgbaColor, StyleId, StyleSheet,
};

const SOURCE_GUTTER_WIDTH_PT: f32 = 40.0;
const SOURCE_PAPER_MARGINS_PT: Edges = Edges::new(16.0, 20.0, 20.0, 48.0);

/// Configures compact paper margins, monospace typography, tight line spacing, and a line-number
/// gutter when raw source mode is revealed, restoring normal margins when hidden.
pub(crate) fn apply_source_mode_presentation(
    view: &mut RichDocumentView,
    revealed: bool,
    context: &mut Context<RichDocumentView>,
) {
    let (style_override, chrome_metrics) = if revealed {
        view.dispatch_programmatic_command(
            RichCommand::SetMargins(SOURCE_PAPER_MARGINS_PT),
            context,
        );
        let style = StyleSheet::empty().with_style(NamedStyle {
            id: StyleId::NORMAL,
            name: "Source".into(),
            text: InlineStyle::default()
                .with_font_family("monospace")
                .with_font_size(10.0),
            space_before_pt: 0.0,
            space_after_pt: 0.0,
            line_height: LineHeight::Multiplier(1.5),
            align: None,
        });
        let mut metrics = BlockChromeMetrics::default();
        metrics.decoration_gutter_pt = SOURCE_GUTTER_WIDTH_PT;
        (ConfigChange::Set(style), ConfigChange::Set(metrics))
    } else {
        view.dispatch_programmatic_command(RichCommand::SetMargins(Edges::MARGINS_NORMAL), context);
        (
            ConfigChange::Clear,
            ConfigChange::Set(BlockChromeMetrics::default()),
        )
    };
    view.configure(
        ViewConfigPatch::new()
            .with_style_override(style_override)
            .with_chrome_metrics(chrome_metrics),
        context,
    );
}

/// Applies the active `gpui-kit` [`Theme::highlight_theme`] syntax colors onto `rich_theme`.
pub(crate) fn apply_app_syntax_theme(rich_theme: &mut RichTheme, context: &App) {
    let Some(app_theme) = context.try_global::<Theme>() else {
        return;
    };
    let syntax = &app_theme.highlight_theme.style.syntax;
    let fallback = if rich_theme.is_dark() {
        SyntaxPalette::dark()
    } else {
        SyntaxPalette::light()
    };
    let resolve = |name: &str, default: Option<RgbaColor>| {
        syntax
            .style(name)
            .and_then(|style| style.color)
            .map(hsla_to_rgba)
            .or(default)
    };

    let mut palette = fallback.clone();
    palette.attribute = resolve("attribute", fallback.attribute);
    palette.boolean = resolve("boolean", fallback.boolean);
    palette.comment = resolve("comment", fallback.comment);
    palette.comment_doc = resolve("comment.doc", fallback.comment_doc);
    palette.constant = resolve("constant", fallback.constant);
    palette.constructor = resolve("constructor", fallback.constructor);
    palette.embedded = resolve("embedded", fallback.embedded);
    palette.emphasis = resolve("emphasis", fallback.emphasis);
    palette.emphasis_strong = resolve("emphasis.strong", fallback.emphasis_strong);
    palette.enum_ = resolve("enum", fallback.enum_);
    palette.function = resolve("function", fallback.function);
    palette.hint = resolve("hint", fallback.hint);
    palette.keyword = resolve("keyword", fallback.keyword);
    palette.label = resolve("label", fallback.label);
    palette.link_text = resolve("link_text", fallback.link_text);
    palette.link_uri = resolve("link_uri", fallback.link_uri);
    palette.number = resolve("number", fallback.number);
    palette.operator = resolve("operator", fallback.operator);
    palette.predictive = resolve("predictive", fallback.predictive);
    palette.preproc = resolve("preproc", fallback.preproc);
    palette.primary = resolve("primary", fallback.primary);
    palette.property = resolve("property", fallback.property);
    palette.punctuation = resolve("punctuation", fallback.punctuation);
    palette.punctuation_bracket = resolve("punctuation.bracket", fallback.punctuation_bracket);
    palette.punctuation_delimiter =
        resolve("punctuation.delimiter", fallback.punctuation_delimiter);
    palette.punctuation_list_marker =
        resolve("punctuation.list_marker", fallback.punctuation_list_marker);
    palette.punctuation_special = resolve("punctuation.special", fallback.punctuation_special);
    palette.string = resolve("string", fallback.string);
    palette.string_escape = resolve("string.escape", fallback.string_escape);
    palette.string_regex = resolve("string.regex", fallback.string_regex);
    palette.string_special = resolve("string.special", fallback.string_special);
    palette.string_special_symbol =
        resolve("string.special.symbol", fallback.string_special_symbol);
    palette.tag = resolve("tag", fallback.tag);
    palette.tag_doctype = resolve("tag.doctype", fallback.tag_doctype);
    palette.text_code_span = resolve("text.code.span", fallback.text_code_span);
    palette.text_literal = resolve("text.literal", fallback.text_literal);
    palette.title = resolve("title", fallback.title);
    palette.type_ = resolve("type", fallback.type_);
    palette.variable = resolve("variable", fallback.variable);
    palette.variable_special = resolve("variable.special", fallback.variable_special);
    palette.variant = resolve("variant", fallback.variant);

    let active_line = app_theme
        .highlight_theme
        .style
        .editor_active_line
        .map(hsla_to_rgba);
    rich_theme.set_extension_theme(SyntaxTheme::new(palette).with_active_line(active_line));
}
