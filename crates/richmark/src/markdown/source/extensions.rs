use crate::slash_commands::{InsertImage, InsertLink};
use gpui_rich::model::{
    command::RichCommand,
    extensions::{
        equation::{InsertEquationBlock, InsertInlineEquation},
        mermaid::{InsertFlowchartDiagram, InsertMermaidDiagram},
    },
    source::{SourceBuffer, SourceEdit},
};
use std::ops::Range;

fn normalize_newlines(text: &str, line_break: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', line_break)
}

fn escape_bracket_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\r' | '\n' => escaped.push(' '),
            ']' => escaped.push_str("\\]"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn format_markdown_destination(url: &str) -> String {
    let sanitized: String = url
        .trim()
        .chars()
        .filter(|character| !matches!(character, '\r' | '\n'))
        .collect();
    if sanitized.contains(|character: char| {
        character.is_whitespace() || matches!(character, '(' | ')' | '<' | '>')
    }) {
        let escaped = sanitized.replace('<', "%3C").replace('>', "%3E");
        format!("<{escaped}>")
    } else {
        sanitized
    }
}

pub(super) fn plan_extension_edit(
    source: &SourceBuffer,
    selection: Range<usize>,
    command: &RichCommand,
) -> Option<Vec<SourceEdit>> {
    if let Some(inline_equation) = command.extension_args::<InsertInlineEquation>() {
        return Some(vec![SourceEdit {
            range: selection,
            text: format!("${}$", inline_equation.source),
        }]);
    }

    if let Some(image) = command.extension_args::<InsertImage>() {
        let alt = escape_bracket_text(&image.alt);
        let destination = format_markdown_destination(&image.url);
        return Some(vec![SourceEdit {
            range: selection,
            text: format!("![{alt}]({destination})"),
        }]);
    }

    if let Some(link) = command.extension_args::<InsertLink>() {
        let label = escape_bracket_text(&link.label);
        let destination = format_markdown_destination(&link.url);
        return Some(vec![SourceEdit {
            range: selection,
            text: format!("[{label}]({destination})"),
        }]);
    }

    let (fence, body) = if let Some(equation) = command.extension_args::<InsertEquationBlock>() {
        ("```math", equation.source.as_str())
    } else if let Some(diagram) = command.extension_args::<InsertMermaidDiagram>() {
        ("```mermaid", diagram.source.as_str())
    } else {
        let diagram = command.extension_args::<InsertFlowchartDiagram>()?;
        ("```flowchart", diagram.source.as_str())
    };
    let (line_index, local_offset) = source.line_position(selection.start)?;
    let line_break = source.line_break_at(line_index);
    let prefix = if local_offset == 0 { "" } else { line_break };
    let body = normalize_newlines(body, line_break);
    Some(vec![SourceEdit {
        range: selection,
        text: format!("{prefix}{fence}{line_break}{body}{line_break}```{line_break}"),
    }])
}
