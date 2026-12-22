use super::super::super::links::{
    decode_wikilink_href, decode_wikilink_image_asset_id, format_wikilink_image_markdown,
    format_wikilink_markdown, parse_wikilink, parse_wikilink_image,
};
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
    let expanded = expand_markdown_image_range(text, selection)?;
    let next_text = match replacement {
        Some((asset_id, alt)) => {
            if let Some(wiki_target) = decode_wikilink_image_asset_id(asset_id) {
                let (width_px, height_px, escaped_pipe) =
                    expanded.wikilink_meta.unwrap_or((None, None, false));
                format_wikilink_image_markdown(
                    wiki_target,
                    (!alt.trim().is_empty()).then_some(alt),
                    width_px,
                    height_px,
                    escaped_pipe,
                )
            } else {
                let escaped_alt = alt.replace('[', "\\[").replace(']', "\\]");
                if asset_id.contains(char::is_whitespace) || asset_id.contains(['(', ')']) {
                    format!("![{escaped_alt}](<{asset_id}>)")
                } else {
                    format!("![{escaped_alt}]({asset_id})")
                }
            }
        }
        None => String::new(),
    };
    Some(vec![SourceEdit {
        range: expanded.range,
        text: next_text,
    }])
}

/// Plans a Markdown source edit updating or unlinking an inline link or wikilink covering `selection`.
pub(super) fn plan_markdown_link_edit(
    source: &SourceBuffer,
    selection: Range<usize>,
    replacement_text: Option<&str>,
    target: Option<&LinkTarget>,
) -> Option<Vec<SourceEdit>> {
    let text = source.text();
    let expanded = expand_markdown_link_range(text, selection)?;
    let label = replacement_text.unwrap_or(&expanded.label);
    let next_text = match target {
        Some(link) => {
            if let Some(wiki_target) = decode_wikilink_href(&link.href) {
                let trimmed = wiki_target.trim();
                if trimmed.is_empty() {
                    label.to_owned()
                } else {
                    format_wikilink_markdown(trimmed, Some(label), expanded.escaped_pipe)
                }
            } else {
                let href = link.href.trim();
                if href.is_empty() {
                    label.to_owned()
                } else if href.contains(char::is_whitespace) || href.contains(['(', ')']) {
                    format!("[{label}](<{href}>)")
                } else {
                    format!("[{label}]({href})")
                }
            }
        }
        None => label.to_owned(),
    };
    Some(vec![SourceEdit {
        range: expanded.range,
        text: next_text,
    }])
}

struct ExpandedLink {
    range: Range<usize>,
    label: String,
    escaped_pipe: bool,
}

struct ExpandedImage {
    range: Range<usize>,
    wikilink_meta: Option<(Option<f32>, Option<f32>, bool)>,
}

fn expand_markdown_image_range(text: &str, selection: Range<usize>) -> Option<ExpandedImage> {
    let current = text.get(selection.clone())?;
    if let Some(parsed) = parse_wikilink_image(current)
        && parsed.consumed == current.len()
    {
        return Some(ExpandedImage {
            range: selection,
            wikilink_meta: Some((parsed.width_px, parsed.height_px, parsed.escaped_pipe)),
        });
    }
    if current.starts_with("![") && (current.ends_with(')') || current.ends_with(']')) {
        return Some(ExpandedImage {
            range: selection,
            wikilink_meta: None,
        });
    }
    let before = text.get(..selection.start)?;
    if let Some(open) = before.rfind("![[")
        && let Some(after) = text.get(open..)
        && let Some(parsed) = parse_wikilink_image(after)
    {
        let end = open + parsed.consumed;
        if end >= selection.end {
            return Some(ExpandedImage {
                range: open..end,
                wikilink_meta: Some((parsed.width_px, parsed.height_px, parsed.escaped_pipe)),
            });
        }
    }
    let open = before.rfind("![")?;
    let after = text.get(open..)?;
    let close_bracket = after.find("](")?;
    let rest = after.get(close_bracket + 2..)?;
    let close_paren = rest.find(')')?;
    let end = open + close_bracket + 2 + close_paren + 1;
    (end >= selection.end).then_some(ExpandedImage {
        range: open..end,
        wikilink_meta: None,
    })
}

fn expand_markdown_link_range(text: &str, selection: Range<usize>) -> Option<ExpandedLink> {
    let current = text.get(selection.clone())?;
    if let Some(parsed) = parse_wikilink(current)
        && parsed.consumed == current.len()
    {
        return Some(ExpandedLink {
            range: selection,
            label: parsed.display.to_owned(),
            escaped_pipe: parsed.escaped_pipe,
        });
    }
    // Check whether `selection` lies inside a wikilink (`[[target]]` or `[[target|alias]]`).
    if let Some(before) = text.get(..selection.start)
        && let Some(open) = before.rfind("[[")
        && !(open > 0 && text.as_bytes().get(open - 1) == Some(&b'!'))
        && let Some(after) = text.get(open..)
        && let Some(parsed) = parse_wikilink(after)
    {
        let end = open + parsed.consumed;
        if end >= selection.end {
            return Some(ExpandedLink {
                range: open..end,
                label: parsed.display.to_owned(),
                escaped_pipe: parsed.escaped_pipe,
            });
        }
    }
    // Case 1: `selection` already covers `[label](url)`
    if current.starts_with('[')
        && current.ends_with(')')
        && let Some(mid) = current.find("](")
    {
        let label = current.get(1..mid)?.to_owned();
        return Some(ExpandedLink {
            range: selection,
            label,
            escaped_pipe: false,
        });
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
    Some(ExpandedLink {
        range: open..end,
        label,
        escaped_pipe: false,
    })
}
