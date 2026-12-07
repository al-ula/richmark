use gpui_rich::model::source::{SourceBuffer, SourceEdit};
use gpui_rich::model::style::LinkTarget;
use std::ops::Range;

/// Plans a Markdown source edit updating or removing an inline image at `selection`.
pub(super) fn plan_markdown_image_edit(
    source: &SourceBuffer,
    selection: Range<usize>,
    replacement: Option<(&str, &str)>,
) -> Option<Vec<SourceEdit>> {
    let text = source.text();
    let range = expand_markdown_image_range(text, selection)?;
    let next_text = match replacement {
        Some((asset_id, alt)) => {
            let escaped_alt = alt.replace('[', "\\[").replace(']', "\\]");
            if asset_id.contains(char::is_whitespace) || asset_id.contains(['(', ')']) {
                format!("![{escaped_alt}](<{asset_id}>)")
            } else {
                format!("![{escaped_alt}]({asset_id})")
            }
        }
        None => String::new(),
    };
    Some(vec![SourceEdit {
        range,
        text: next_text,
    }])
}

/// Plans a Markdown source edit updating or unlinking an inline link covering `selection`.
pub(super) fn plan_markdown_link_edit(
    source: &SourceBuffer,
    selection: Range<usize>,
    replacement_text: Option<&str>,
    target: Option<&LinkTarget>,
) -> Option<Vec<SourceEdit>> {
    let text = source.text();
    let (full_range, existing_label) = expand_markdown_link_range(text, selection)?;
    let label = replacement_text.unwrap_or(&existing_label);
    let next_text = match target {
        Some(link) => {
            let href = link.href.trim();
            if href.is_empty() {
                label.to_owned()
            } else if href.contains(char::is_whitespace) || href.contains(['(', ')']) {
                format!("[{label}](<{href}>)")
            } else {
                format!("[{label}]({href})")
            }
        }
        None => label.to_owned(),
    };
    Some(vec![SourceEdit {
        range: full_range,
        text: next_text,
    }])
}

fn expand_markdown_image_range(text: &str, selection: Range<usize>) -> Option<Range<usize>> {
    let current = text.get(selection.clone())?;
    if current.starts_with("![") && (current.ends_with(')') || current.ends_with(']')) {
        return Some(selection);
    }
    let before = text.get(..selection.start)?;
    let open = before.rfind("![")?;
    let after = text.get(open..)?;
    let close_bracket = after.find("](")?;
    let rest = after.get(close_bracket + 2..)?;
    let close_paren = rest.find(')')?;
    let end = open + close_bracket + 2 + close_paren + 1;
    (end >= selection.end).then_some(open..end)
}

fn expand_markdown_link_range(
    text: &str,
    selection: Range<usize>,
) -> Option<(Range<usize>, String)> {
    let current = text.get(selection.clone())?;
    // Case 1: `selection` already covers `[label](url)`
    if current.starts_with('[')
        && current.ends_with(')')
        && let Some(mid) = current.find("](")
    {
        let label = current.get(1..mid)?.to_owned();
        return Some((selection, label));
    }
    // Case 2: `selection` covers the visible label inside `[label](url)`
    let before = text.get(..selection.start)?;
    let open = before.rfind('[')?;
    if open > 0 && text.as_bytes().get(open - 1) == Some(&b'!') {
        return None;
    }
    let after = text.get(open..)?;
    let mid = after.find("](")?;
    let rest = after.get(mid + 2..)?;
    let close_paren = rest.find(')')?;
    let end = open + mid + 2 + close_paren + 1;
    if end < selection.end {
        return None;
    }
    let label = text.get(open + 1..open + mid)?.to_owned();
    Some((open..end, label))
}
