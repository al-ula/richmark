use crate::frontmatter::{FRONTMATTER_KIND, FrontmatterData};
use crate::markdown::codec::{
    MarkdownCodecConfig, decode_wikilink_href, decode_wikilink_image_asset_id,
    format_wikilink_image_markdown, format_wikilink_markdown,
};
use gpui_rich::model::anchors::{AnchorId, FOOTNOTE_BODY_KIND, footnote_reference_id_from_payload};
use gpui_rich::model::block::{
    BlockId, BlockKind, BlockNode, Document, ListId, ListKind, TableBlock, block_kinds,
};
use gpui_rich::model::codec::CodecError;
use gpui_rich::model::edit::structure::ordered_list_markers;
use gpui_rich::model::extensions::equation::{
    EQUATION_BLOCK_KIND, EquationBlockData, INLINE_EQUATION_KIND, InlineEquationData,
};
use gpui_rich::model::extensions::mermaid::{MERMAID_KIND, MermaidData};
use gpui_rich::model::inline::{InlineContent, InlineObject, OBJECT_REPLACEMENT_CHAR};
use gpui_rich::model::style::{BaselineShift, FontWeight, LinkTarget, TextAlign};
use std::collections::HashMap;

// ============================================================================
// Markdown Encoding
// ============================================================================

struct FootnoteEncodingMaps {
    by_anchor: HashMap<AnchorId, u32>,
    by_block: HashMap<BlockId, u32>,
    ordered_markers: HashMap<BlockId, String>,
}

pub(super) fn encode_markdown_document(
    document: &Document,
    config: MarkdownCodecConfig,
    output: &mut String,
) -> Result<(), CodecError> {
    let by_anchor = document.anchors().footnote_number_map(document);
    let mut by_block = HashMap::new();
    let mut next_fallback = by_anchor.values().copied().max().unwrap_or(0) + 1;
    for footnote in document.anchors().footnotes() {
        let number = by_anchor.get(&footnote.id).copied().unwrap_or_else(|| {
            let assigned = next_fallback;
            next_fallback += 1;
            assigned
        });
        by_block.insert(footnote.block_id, number);
    }
    let footnotes = FootnoteEncodingMaps {
        by_anchor,
        by_block,
        ordered_markers: ordered_list_markers(document),
    };
    encode_markdown_blocks(document.blocks(), "", config, &footnotes, output)
}

fn encode_markdown_blocks(
    blocks: &[BlockNode],
    line_prefix: &str,
    config: MarkdownCodecConfig,
    footnotes: &FootnoteEncodingMaps,
    output: &mut String,
) -> Result<(), CodecError> {
    let mut ordered_counters: HashMap<(ListId, u8), usize> = HashMap::new();

    for (index, block) in blocks.iter().enumerate() {
        let is_list_item = block.kind().list_item_data().is_some();
        let prev_is_list_item = index
            .checked_sub(1)
            .and_then(|prev| blocks.get(prev))
            .is_some_and(|prev| prev.kind().list_item_data().is_some());

        if index > 0 {
            if is_list_item && prev_is_list_item {
                output.push('\n');
            } else {
                output.push('\n');
                if !line_prefix.is_empty() {
                    output.push_str(line_prefix.trim_end());
                }
                output.push('\n');
            }
        }

        match block.kind() {
            BlockKind::Text {
                kind,
                data,
                content,
            } => match kind.as_ref() {
                block_kinds::HEADING => {
                    let level = block.kind().heading_data().map(|h| h.level).unwrap_or(1);
                    output.push_str(line_prefix);
                    let clamped = level.clamp(1, 6) as usize;
                    for _ in 0..clamped {
                        output.push('#');
                    }
                    output.push(' ');
                    output.push_str(&encode_markdown_inline(content, config, footnotes));
                }
                block_kinds::LIST_ITEM => {
                    if let Some(item) = block.kind().list_item_data() {
                        ordered_counters.retain(|&(id, level), _| {
                            id != item.list_id || level <= item.indent_level
                        });
                        output.push_str(line_prefix);
                        for _ in 0..(item.indent_level as usize) {
                            output.push_str("  ");
                        }
                        match item.kind {
                            ListKind::Bullet => output.push_str("- "),
                            ListKind::Checklist => {
                                if item.checked.unwrap_or(false) {
                                    output.push_str("- [x] ");
                                } else {
                                    output.push_str("- [ ] ");
                                }
                            }
                            ListKind::Ordered(_) => {
                                if let Some(marker) = footnotes.ordered_markers.get(&block.id()) {
                                    output.push_str(marker);
                                    output.push_str(". ");
                                } else {
                                    let counter = ordered_counters
                                        .entry((item.list_id, item.indent_level))
                                        .or_insert(0);
                                    *counter += 1;
                                    output.push_str(&format!("{counter}. "));
                                }
                            }
                        }
                        output.push_str(&encode_markdown_inline(content, config, footnotes));
                    }
                }
                block_kinds::CODE_BLOCK => {
                    output.push_str(line_prefix);
                    output.push_str("```");
                    if let Some(code) = block.kind().code_block_data()
                        && let Some(lang) = &code.language
                    {
                        output.push_str(lang);
                    }
                    output.push('\n');
                    for line in content.text.split('\n') {
                        output.push_str(line_prefix);
                        output.push_str(line);
                        output.push('\n');
                    }
                    output.push_str(line_prefix);
                    output.push_str("```");
                }
                block_kinds::PARAGRAPH => {
                    let rendered = encode_markdown_inline(content, config, footnotes);
                    for (line_idx, line) in rendered.split('\n').enumerate() {
                        if line_idx > 0 {
                            output.push_str("  \n");
                        }
                        output.push_str(line_prefix);
                        output.push_str(line);
                    }
                }
                _ => {
                    output.push_str(line_prefix);
                    let payload = serde_json::to_string(data)
                        .map_err(|error| CodecError::serialize("markdown", error.to_string()))?;
                    output.push_str(&format!("<!-- gpui-rich:{kind} {payload} -->\n"));
                    let rendered = encode_markdown_inline(content, config, footnotes);
                    for (line_idx, line) in rendered.split('\n').enumerate() {
                        if line_idx > 0 {
                            output.push_str("  \n");
                        }
                        output.push_str(line_prefix);
                        output.push_str(line);
                    }
                }
            },
            BlockKind::Container {
                kind,
                data,
                children,
                ..
            } => {
                if kind.as_ref() == block_kinds::BLOCKQUOTE {
                    let nested_prefix = format!("{line_prefix}> ");
                    encode_markdown_blocks(children, &nested_prefix, config, footnotes, output)?;
                } else if kind.as_ref() == FOOTNOTE_BODY_KIND
                    && let Some(&number) = footnotes.by_block.get(&block.id())
                {
                    let mut body_output = String::new();
                    encode_markdown_blocks(children, "", config, footnotes, &mut body_output)?;
                    output.push_str(line_prefix);
                    output.push_str(&format!("[^{number}]: "));
                    for (line_idx, line) in body_output.split('\n').enumerate() {
                        if line_idx > 0 {
                            output.push('\n');
                            if !line.is_empty() {
                                output.push_str(line_prefix);
                                output.push_str("  ");
                            }
                        }
                        output.push_str(line);
                    }
                } else {
                    output.push_str(line_prefix);
                    let payload = serde_json::to_string(data)
                        .map_err(|error| CodecError::serialize("markdown", error.to_string()))?;
                    output.push_str(&format!("<!-- gpui-rich:{kind} {payload} -->\n"));
                    let nested_prefix = format!("{line_prefix}> ");
                    encode_markdown_blocks(children, &nested_prefix, config, footnotes, output)?;
                }
            }
            BlockKind::Grid { table, .. } => {
                encode_markdown_table(table, line_prefix, config, footnotes, output);
            }
            BlockKind::Leaf { kind, data } => {
                if kind.as_ref() == block_kinds::HORIZONTAL_RULE {
                    output.push_str(line_prefix);
                    output.push_str("---");
                } else if config.frontmatter
                    && kind.as_ref() == FRONTMATTER_KIND
                    && let Ok(frontmatter) = data.try_as_typed::<FrontmatterData>()
                {
                    let rendered = frontmatter.to_delimited_markdown();
                    for (line_idx, line) in rendered.split('\n').enumerate() {
                        if line_idx > 0 {
                            output.push('\n');
                        }
                        output.push_str(line_prefix);
                        output.push_str(line);
                    }
                } else if config.mermaid_fences
                    && kind.as_ref() == MERMAID_KIND
                    && let Ok(mermaid) = data.try_as_typed::<MermaidData>()
                {
                    output.push_str(line_prefix);
                    output.push_str("```mermaid\n");
                    for line in mermaid.source.split('\n') {
                        output.push_str(line_prefix);
                        output.push_str(line);
                        output.push('\n');
                    }
                    output.push_str(line_prefix);
                    output.push_str("```");
                } else if config.math_expressions
                    && kind.as_ref() == EQUATION_BLOCK_KIND
                    && let Ok(equation) = data.try_as_typed::<EquationBlockData>()
                {
                    output.push_str(line_prefix);
                    output.push_str("$$\n");
                    for line in equation.source.split('\n') {
                        output.push_str(line_prefix);
                        output.push_str(line);
                        output.push('\n');
                    }
                    output.push_str(line_prefix);
                    output.push_str("$$");
                } else {
                    output.push_str(line_prefix);
                    let payload = serde_json::to_string(data)
                        .map_err(|error| CodecError::serialize("markdown", error.to_string()))?;
                    output.push_str(&format!("<!-- gpui-rich:{kind} {payload} -->"));
                }
            }
        }
    }
    Ok(())
}

fn encode_markdown_table(
    table: &TableBlock,
    line_prefix: &str,
    config: MarkdownCodecConfig,
    footnotes: &FootnoteEncodingMaps,
    output: &mut String,
) {
    if table.rows.is_empty() {
        return;
    }
    let col_count = table.grid_col_count();
    let (_, placements, occupancy) = table.resolve_grid();

    let render_row = |row_idx: usize| -> Vec<(String, TextAlign)> {
        let mut cells = Vec::with_capacity(col_count);
        for col in 0..col_count {
            let text_and_align = occupancy
                .get(row_idx)
                .and_then(|row_slots| row_slots.get(col))
                .and_then(|slot| *slot)
                .and_then(|placement_idx| placements.get(placement_idx))
                .and_then(|placement| {
                    if placement.row_index != row_idx || placement.visual_col != col {
                        return None;
                    }
                    let cell = table
                        .rows
                        .get(placement.row_index)?
                        .cells
                        .get(placement.cell_index)?;
                    let align = cell
                        .blocks
                        .first()
                        .and_then(|block| block.style().align)
                        .unwrap_or(TextAlign::Left);
                    let joined: Vec<String> = cell
                        .blocks
                        .iter()
                        .filter_map(|block| block.kind().inline_content())
                        .map(|inline| encode_markdown_inline(inline, config, footnotes))
                        .collect();
                    Some((joined.join("<br>").replace('|', "\\|"), align))
                })
                .unwrap_or_else(|| (String::new(), TextAlign::Left));
            cells.push(text_and_align);
        }
        cells
    };

    for row_idx in 0..table.rows.len() {
        if row_idx > 0 {
            output.push('\n');
        }
        let cells = render_row(row_idx);
        output.push_str(line_prefix);
        output.push('|');
        for (cell_text, _) in &cells {
            output.push(' ');
            output.push_str(cell_text);
            output.push_str(" |");
        }
        if row_idx == 0 {
            output.push('\n');
            output.push_str(line_prefix);
            output.push('|');
            for (_, align) in &cells {
                let separator = match align {
                    TextAlign::Center => " :---: |",
                    TextAlign::Right => " ---: |",
                    TextAlign::Left | TextAlign::Justify => " --- |",
                };
                output.push_str(separator);
            }
        }
    }
}

fn encode_markdown_inline(
    content: &InlineContent,
    config: MarkdownCodecConfig,
    footnotes: &FootnoteEncodingMaps,
) -> String {
    if content.is_empty() {
        return String::new();
    }
    let mut output = String::with_capacity(content.text.len());
    for span in &content.spans {
        let Some(slice) = content.text.get(span.range.clone()) else {
            continue;
        };
        let mut inner = String::new();
        for (rel_idx, character) in slice.char_indices() {
            let abs_idx = span.range.start + rel_idx;
            if character == OBJECT_REPLACEMENT_CHAR
                && let Some(entry) = content.object_at(abs_idx)
            {
                match &entry.object {
                    InlineObject::Image {
                        asset_id,
                        alt,
                        width_pt,
                        height_pt,
                        ..
                    } => {
                        if config.wikilinks
                            && let Some(target) = decode_wikilink_image_asset_id(asset_id.as_str())
                        {
                            let width_px = (*width_pt > 0.0).then_some(*width_pt * (4.0 / 3.0));
                            let height_px = (*height_pt > 0.0).then_some(*height_pt * (4.0 / 3.0));
                            inner.push_str(&format_wikilink_image_markdown(
                                target,
                                (!alt.is_empty()).then_some(alt.as_str()),
                                width_px,
                                height_px,
                                false,
                            ));
                        } else {
                            inner.push_str("![");
                            inner.push_str(alt);
                            inner.push_str("](");
                            inner.push_str(&format_markdown_destination(asset_id.as_str()));
                            inner.push(')');
                        }
                    }
                    InlineObject::SmartChip { label, .. } => {
                        inner.push_str(label);
                    }
                    InlineObject::FootnoteRef { index } => {
                        inner.push_str(&format!("[^{index}]"));
                    }
                    InlineObject::Custom { kind, data } => {
                        if let Some(anchor_id) = footnote_reference_id_from_payload(kind, data)
                            && let Some(&number) = footnotes.by_anchor.get(&anchor_id)
                        {
                            inner.push_str(&format!("[^{number}]"));
                        } else if config.math_expressions
                            && kind.as_ref() == INLINE_EQUATION_KIND
                            && let Ok(equation) = data.try_as_typed::<InlineEquationData>()
                        {
                            let single_line = equation
                                .source
                                .replace("\r\n", " ")
                                .replace(['\n', '\r'], " ");
                            inner.push('$');
                            inner.push_str(single_line.trim());
                            inner.push('$');
                        } else {
                            inner.push_str(&format!("[{kind}]"));
                        }
                    }
                    _ => inner.push(character),
                }
            } else {
                inner.push(character);
            }
        }

        let style = &span.style;
        let mut formatted = inner;
        if style.inline_code == Some(true) {
            formatted = format_markdown_code_span(&formatted);
        } else {
            if style
                .weight
                .is_some_and(|weight| weight >= FontWeight::BOLD)
            {
                formatted = format!("**{formatted}**");
            }
            if style.italic == Some(true) {
                formatted = format!("*{formatted}*");
            }
            if style.strikethrough == Some(true) {
                formatted = format!("~~{formatted}~~");
            }
            if style.underline.is_some() && style.link.is_none() {
                formatted = format!("<u>{formatted}</u>");
            }
            match style.baseline_shift {
                Some(BaselineShift::Superscript) => {
                    formatted = format!("<sup>{formatted}</sup>");
                }
                Some(BaselineShift::Subscript) => {
                    formatted = format!("<sub>{formatted}</sub>");
                }
                _ => {}
            }
        }
        if let Some(link) = &style.link {
            formatted = format_markdown_link(&formatted, link, config);
        }
        output.push_str(&formatted);
    }
    output
}

fn format_markdown_code_span(code: &str) -> String {
    let mut max_run = 0usize;
    let mut current_run = 0usize;
    for byte in code.bytes() {
        if byte == b'`' {
            current_run += 1;
            max_run = max_run.max(current_run);
        } else {
            current_run = 0;
        }
    }
    let fence = "`".repeat(max_run + 1);
    let needs_pad = code.starts_with('`')
        || code.ends_with('`')
        || (code.starts_with(' ') && code.ends_with(' ') && !code.bytes().all(|b| b == b' '));
    if needs_pad {
        format!("{fence} {code} {fence}")
    } else {
        format!("{fence}{code}{fence}")
    }
}

fn format_markdown_link(label: &str, link: &LinkTarget, config: MarkdownCodecConfig) -> String {
    if config.wikilinks
        && let Some(target) = decode_wikilink_href(&link.href)
    {
        return format_wikilink_markdown(target, Some(label), false);
    }
    let destination = format_markdown_destination(&link.href);
    match &link.title {
        Some(title) => {
            let escaped = title.replace('\\', "\\\\").replace('"', "\\\"");
            format!("[{label}]({destination} \"{escaped}\")")
        }
        None => format!("[{label}]({destination})"),
    }
}

fn format_markdown_destination(href: &str) -> String {
    if href.contains(char::is_whitespace) || has_unbalanced_parens(href) {
        format!("<{href}>")
    } else {
        href.to_owned()
    }
}

fn has_unbalanced_parens(input: &str) -> bool {
    let mut depth = 0isize;
    for byte in input.bytes() {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    depth != 0
}
