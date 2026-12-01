use super::*;

pub(super) fn block_to_plain_text(
    block: &ClipboardBlock,
    formatter: &dyn ClipboardCustomFormatter,
) -> String {
    match block {
        ClipboardBlock::Paragraph { content, .. }
        | ClipboardBlock::Heading { content, .. }
        | ClipboardBlock::ListItem { content, .. }
        | ClipboardBlock::CodeBlock { content, .. } => inline_to_plain_text(content, formatter),
        ClipboardBlock::CustomText {
            kind,
            data,
            content,
            ..
        } => {
            let body = inline_to_plain_text(content, formatter);
            if let Some(prefix) = formatter.plain_text_block(BlockShapeKind::Text, kind, data) {
                if body.is_empty() {
                    prefix
                } else {
                    format!("{prefix}\n{body}")
                }
            } else {
                body
            }
        }
        ClipboardBlock::Blockquote(children) => children
            .iter()
            .map(|child| block_to_plain_text(child, formatter))
            .collect::<Vec<_>>()
            .join("\n"),
        ClipboardBlock::CustomContainer {
            kind,
            data,
            children,
            ..
        } => {
            let body = children
                .iter()
                .map(|child| block_to_plain_text(child, formatter))
                .collect::<Vec<_>>()
                .join("\n");
            if let Some(prefix) = formatter.plain_text_block(BlockShapeKind::Container, kind, data)
            {
                if body.is_empty() {
                    prefix
                } else {
                    format!("{prefix}\n{body}")
                }
            } else {
                body
            }
        }
        ClipboardBlock::Table(table) => table_to_plain_text(table, formatter),
        ClipboardBlock::CustomGrid { kind, data, table } => {
            let body = table_to_plain_text(table, formatter);
            if let Some(prefix) = formatter.plain_text_block(BlockShapeKind::Grid, kind, data) {
                if body.is_empty() {
                    prefix
                } else {
                    format!("{prefix}\n{body}")
                }
            } else {
                body
            }
        }
        ClipboardBlock::HorizontalRule => "---".into(),
        ClipboardBlock::Custom { kind, data } => formatter
            .plain_text_block(BlockShapeKind::Leaf, kind, data)
            .unwrap_or_else(|| format!("[{kind}]")),
    }
}

fn inline_to_plain_text(
    content: &InlineContent,
    formatter: &dyn ClipboardCustomFormatter,
) -> String {
    if content.objects.is_empty() {
        return content.text.clone();
    }
    let mut output = String::with_capacity(content.text.len());
    for (byte_index, character) in content.text.char_indices() {
        if character == OBJECT_REPLACEMENT_CHAR
            && let Some(entry) = content.object_at(byte_index)
        {
            match &entry.object {
                InlineObject::Image { alt, .. } => output.push_str(alt),
                InlineObject::SmartChip { label, .. } => output.push_str(label),
                InlineObject::FootnoteRef { index } => {
                    output.push_str(&format!("[{index}]"));
                }
                InlineObject::Custom { kind, data } => {
                    if let Some(custom_text) = formatter.plain_text_inline(kind, data) {
                        output.push_str(&custom_text);
                    } else {
                        output.push_str(&format!("[{kind}]"));
                    }
                }
            }
        } else {
            output.push(character);
        }
    }
    output
}

pub(super) fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut clamped = offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    clamped
}
