use super::*;

// ============================================================================
// HTML Serialization
// ============================================================================

pub(in super::super) fn write_blocks_html(
    blocks: &[ClipboardBlock],
    formatter: &dyn ClipboardCustomFormatter,
    output: &mut String,
) {
    let mut index = 0usize;
    while index < blocks.len() {
        if let ClipboardBlock::ListItem { kind, .. } = &blocks[index] {
            let is_ordered = matches!(kind, ListKind::Ordered(_));
            let tag = if is_ordered { "ol" } else { "ul" };
            let list_kind_attr = match kind {
                ListKind::Bullet => "bullet",
                ListKind::Ordered(NumberStyle::Decimal) => "decimal",
                ListKind::Ordered(NumberStyle::LowerAlpha) => "lower-alpha",
                ListKind::Ordered(NumberStyle::LowerRoman) => "lower-roman",
                ListKind::Checklist => "checklist",
            };
            output.push_str(&format!("<{tag} data-gpui-rich-list=\"{list_kind_attr}\">"));
            while let Some(ClipboardBlock::ListItem {
                kind: item_kind,
                indent_level,
                checked,
                content,
                align,
                ..
            }) = blocks.get(index)
            {
                if matches!(item_kind, ListKind::Ordered(_)) != is_ordered {
                    break;
                }
                output.push_str("<li");
                if *indent_level > 0 {
                    output.push_str(&format!(" data-gpui-rich-indent=\"{indent_level}\""));
                }
                if let Some(is_checked) = checked {
                    output.push_str(&format!(" data-checked=\"{is_checked}\""));
                }
                write_align_style_attr(*align, output);
                output.push('>');
                write_inline_html(content, formatter, output);
                output.push_str("</li>");
                index += 1;
            }
            output.push_str(&format!("</{tag}>"));
            continue;
        }

        if let Some(block) = blocks.get(index) {
            write_single_block_html(block, formatter, output);
        }
        index += 1;
    }
}

fn write_single_block_html(
    block: &ClipboardBlock,
    formatter: &dyn ClipboardCustomFormatter,
    output: &mut String,
) {
    match block {
        ClipboardBlock::Paragraph { content, align } => {
            output.push_str("<p");
            write_align_style_attr(*align, output);
            output.push('>');
            write_inline_html(content, formatter, output);
            output.push_str("</p>");
        }
        ClipboardBlock::Heading {
            level,
            content,
            align,
        } => {
            let clamped = (*level).clamp(1, 6);
            output.push_str(&format!("<h{clamped}"));
            write_align_style_attr(*align, output);
            output.push('>');
            write_inline_html(content, formatter, output);
            output.push_str(&format!("</h{clamped}>"));
        }
        ClipboardBlock::ListItem { content, .. } => {
            output.push_str("<li>");
            write_inline_html(content, formatter, output);
            output.push_str("</li>");
        }
        ClipboardBlock::Blockquote(children) => {
            output.push_str("<blockquote>");
            write_blocks_html(children, formatter, output);
            output.push_str("</blockquote>");
        }
        ClipboardBlock::CodeBlock { language, content } => {
            output.push_str("<pre><code");
            if let Some(lang) = language {
                output.push_str(" class=\"language-");
                push_escaped_html(lang, output);
                output.push('"');
            }
            output.push('>');
            push_escaped_html(&content.text, output);
            output.push_str("</code></pre>");
        }
        ClipboardBlock::Table(table) => {
            output.push_str("<table");
            if !table.column_kinds.is_empty() {
                output.push_str(" data-rich-column-kinds=\"");
                for (index, (column, kind)) in table.column_kinds.iter().enumerate() {
                    if index > 0 {
                        output.push(',');
                    }
                    output.push_str(&column.to_string());
                    output.push(':');
                    output.push_str(kind.as_str());
                }
                output.push('"');
            }
            output.push_str("><tbody>");
            for row in &table.rows {
                output.push_str("<tr>");
                let cell_tag = if row.is_header { "th" } else { "td" };
                for cell in &row.cells {
                    output.push_str(&format!("<{cell_tag}"));
                    if cell.colspan > 1 {
                        output.push_str(&format!(" colspan=\"{}\"", cell.colspan));
                    }
                    if cell.rowspan > 1 {
                        output.push_str(&format!(" rowspan=\"{}\"", cell.rowspan));
                    }
                    output.push('>');
                    write_blocks_html(&cell.blocks, formatter, output);
                    output.push_str(&format!("</{cell_tag}>"));
                }
                output.push_str("</tr>");
            }
            output.push_str("</tbody></table>");
        }
        ClipboardBlock::HorizontalRule => {
            output.push_str("<hr>");
        }
        ClipboardBlock::Custom { kind, data } => {
            if let Some(custom_html) = formatter.html_block(BlockShapeKind::Leaf, kind, data) {
                output.push_str(&custom_html);
            } else {
                let payload = serde_json::to_string(data).unwrap_or_else(|_| "null".into());
                output.push_str("<div data-gpui-rich-custom-block=\"");
                push_escaped_html(kind, output);
                output.push_str("\" data-gpui-rich-payload=\"");
                push_escaped_html(&payload, output);
                output.push_str("\">");
                push_escaped_html(
                    &formatter
                        .plain_text_block(BlockShapeKind::Leaf, kind, data)
                        .unwrap_or_else(|| format!("[{kind}]")),
                    output,
                );
                output.push_str("</div>");
            }
        }
        ClipboardBlock::CustomText {
            kind,
            data,
            content,
            align,
        } => {
            if let Some(custom_html) = formatter.html_block(BlockShapeKind::Text, kind, data) {
                output.push_str(&custom_html);
            } else {
                let payload = serde_json::to_string(data).unwrap_or_else(|_| "null".into());
                output.push_str("<div data-gpui-rich-custom-text=\"");
                push_escaped_html(kind, output);
                output.push_str("\" data-gpui-rich-payload=\"");
                push_escaped_html(&payload, output);
                output.push('"');
                write_align_style_attr(*align, output);
                output.push('>');
                write_inline_html(content, formatter, output);
                output.push_str("</div>");
            }
        }
        ClipboardBlock::CustomContainer {
            kind,
            data,
            children,
            ..
        } => {
            if let Some(custom_html) = formatter.html_block(BlockShapeKind::Container, kind, data) {
                output.push_str(&custom_html);
            } else {
                let payload = serde_json::to_string(data).unwrap_or_else(|_| "null".into());
                output.push_str("<div data-gpui-rich-custom-container=\"");
                push_escaped_html(kind, output);
                output.push_str("\" data-gpui-rich-payload=\"");
                push_escaped_html(&payload, output);
                output.push_str("\">");
                write_blocks_html(children, formatter, output);
                output.push_str("</div>");
            }
        }
        ClipboardBlock::CustomGrid { kind, data, table } => {
            if let Some(custom_html) = formatter.html_block(BlockShapeKind::Grid, kind, data) {
                output.push_str(&custom_html);
            } else {
                write_single_block_html(&ClipboardBlock::Table(table.clone()), formatter, output);
            }
        }
    }
}

fn write_align_style_attr(align: TextAlign, output: &mut String) {
    let css = match align {
        TextAlign::Left => return,
        TextAlign::Center => "center",
        TextAlign::Right => "right",
        TextAlign::Justify => "justify",
    };
    output.push_str(&format!(" style=\"text-align:{css}\""));
}

pub(in super::super) fn write_inline_html(
    content: &InlineContent,
    formatter: &dyn ClipboardCustomFormatter,
    output: &mut String,
) {
    if content.is_empty() {
        return;
    }
    for span in &content.spans {
        let Some(slice) = content.text.get(span.range.clone()) else {
            continue;
        };
        let style = &span.style;
        let mut close_tags: Vec<&'static str> = Vec::new();

        if let Some(link) = &style.link
            && is_safe_href(&link.href)
        {
            output.push_str("<a href=\"");
            push_escaped_html(&link.href, output);
            output.push('"');
            if let Some(title) = &link.title {
                output.push_str(" title=\"");
                push_escaped_html(title, output);
                output.push('"');
            }
            output.push('>');
            close_tags.push("</a>");
        }

        let css_props = inline_style_css(style);
        if !css_props.is_empty() {
            output.push_str("<span style=\"");
            output.push_str(&css_props);
            output.push_str("\">");
            close_tags.push("</span>");
        }

        if style
            .weight
            .is_some_and(|weight| weight >= FontWeight::BOLD)
        {
            output.push_str("<strong>");
            close_tags.push("</strong>");
        }
        if style.italic == Some(true) {
            output.push_str("<em>");
            close_tags.push("</em>");
        }
        if style.underline.is_some() {
            output.push_str("<u>");
            close_tags.push("</u>");
        }
        if style.strikethrough == Some(true) {
            output.push_str("<s>");
            close_tags.push("</s>");
        }
        if style.inline_code == Some(true) {
            output.push_str("<code>");
            close_tags.push("</code>");
        }
        match style.baseline_shift {
            Some(BaselineShift::Superscript) => {
                output.push_str("<sup>");
                close_tags.push("</sup>");
            }
            Some(BaselineShift::Subscript) => {
                output.push_str("<sub>");
                close_tags.push("</sub>");
            }
            _ => {}
        }

        for (rel_index, character) in slice.char_indices() {
            let abs_index = span.range.start + rel_index;
            if character == OBJECT_REPLACEMENT_CHAR
                && let Some(entry) = content.object_at(abs_index)
            {
                write_inline_object_html(&entry.object, formatter, output);
            } else if character == '\n' {
                output.push_str("<br>");
            } else {
                push_escaped_char(character, output);
            }
        }

        for closing in close_tags.into_iter().rev() {
            output.push_str(closing);
        }
    }
}

fn write_inline_object_html(
    object: &InlineObject,
    formatter: &dyn ClipboardCustomFormatter,
    output: &mut String,
) {
    match object {
        InlineObject::Image {
            asset_id,
            alt,
            width_pt,
            height_pt,
            ..
        } => {
            let attribute = match asset_id.source() {
                ImageAssetSource::Linked(_) => "<img data-asset-id=\"",
                ImageAssetSource::Bundled(_) => "<img src=\"",
            };
            output.push_str(attribute);
            push_escaped_html(asset_id.as_str(), output);
            output.push_str("\" alt=\"");
            push_escaped_html(alt, output);
            output.push_str(&format!(
                "\" width=\"{}\" height=\"{}\">",
                width_pt.round() as i32,
                height_pt.round() as i32
            ));
        }
        InlineObject::SmartChip { kind, label, .. } => {
            let chip_kind = match kind {
                ChipKind::Person => "person",
                ChipKind::Date => "date",
                ChipKind::Document => "document",
                ChipKind::Tag => "tag",
            };
            output.push_str(&format!("<span data-gpui-rich-chip=\"{chip_kind}\">"));
            push_escaped_html(label, output);
            output.push_str("</span>");
        }
        InlineObject::FootnoteRef { index } => {
            output.push_str(&format!(
                "<sup data-gpui-rich-footnote=\"{index}\">[{index}]</sup>"
            ));
        }
        InlineObject::Custom { kind, data } => {
            if let Some(custom_html) = formatter.html_inline(kind, data) {
                output.push_str(&custom_html);
            } else {
                let payload = serde_json::to_string(data).unwrap_or_else(|_| "null".into());
                output.push_str("<span data-gpui-rich-custom-inline=\"");
                push_escaped_html(kind, output);
                output.push_str("\" data-gpui-rich-payload=\"");
                push_escaped_html(&payload, output);
                output.push_str("\">");
                push_escaped_html(
                    &formatter
                        .plain_text_inline(kind, data)
                        .unwrap_or_else(|| format!("[{kind}]")),
                    output,
                );
                output.push_str("</span>");
            }
        }
    }
}

fn inline_style_css(style: &InlineStyle) -> String {
    let mut parts = Vec::new();
    if let Some(font_family) = &style.font_family {
        let mut escaped = String::new();
        push_escaped_html(font_family, &mut escaped);
        parts.push(format!("font-family:'{escaped}'"));
    }
    if let Some(color) = style.color {
        parts.push(format_rgba_css("color", color));
    }
    if let Some(background) = style.background {
        parts.push(format_rgba_css("background-color", background));
    }
    if let Some(font_size_pt) = style.font_size_pt {
        parts.push(format!("font-size:{font_size_pt:.1}pt"));
    }
    parts.join(";")
}

fn format_rgba_css(property: &str, color: RgbaColor) -> String {
    if color.a == 255 {
        format!("{property}:#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
    } else {
        let alpha = f32::from(color.a) / 255.0;
        format!(
            "{property}:rgba({},{},{},{alpha:.2})",
            color.r, color.g, color.b
        )
    }
}

fn push_escaped_html(input: &str, output: &mut String) {
    for character in input.chars() {
        push_escaped_char(character, output);
    }
}

fn push_escaped_char(character: char, output: &mut String) {
    match character {
        '&' => output.push_str("&amp;"),
        '<' => output.push_str("&lt;"),
        '>' => output.push_str("&gt;"),
        '"' => output.push_str("&quot;"),
        '\'' => output.push_str("&#39;"),
        _ => output.push(character),
    }
}
