mod delimiters;
mod entities;

use self::delimiters::{parse_code_span, parse_delimited};
pub(super) use self::entities::{decode_entities_in_string, parse_html_entity};
use super::MarkdownCodecConfig;
use super::links::{
    FootnoteTarget, MarkdownLinkContext, normalize_label, parse_angle_autolink,
    parse_bare_autolink, parse_footnote_reference, parse_link_or_image, parse_wikilink,
};
use gpui_rich::model::anchors::footnote_reference;
use gpui_rich::model::extensions::equation::{InlineEquationData, InlineEquationSpec};
use gpui_rich::model::inline::{
    ImageAssetId, InlineContent, InlineObject, InlineVAlign, StyleSpan,
};
use gpui_rich::model::source::{SourceChange, SourceTextMap};
use gpui_rich::model::style::{BaselineShift, InlineStyle, LinkTarget, UnderlineKind};
use std::ops::Range;

pub(super) fn parse_markdown_inline_math(rest: &str) -> Option<(&str, usize)> {
    if !rest.starts_with('$') || rest.starts_with("$$") {
        return None;
    }
    let after_open = rest.get(1..)?;
    let first_char = after_open.chars().next()?;
    if first_char.is_whitespace() || first_char == '$' {
        return None;
    }

    let bytes = after_open.as_bytes();
    let mut offset = 0usize;
    let mut escaped = false;
    while offset < bytes.len() {
        let byte = bytes[offset];
        if escaped {
            escaped = false;
            offset += 1;
            continue;
        }
        if byte == b'\\' {
            escaped = true;
            offset += 1;
            continue;
        }
        if byte == b'$' {
            // Reject double-dollar inside inline math and trailing whitespace before closing `$`.
            if bytes.get(offset + 1) == Some(&b'$') {
                return None;
            }
            let inner = after_open.get(..offset)?;
            if inner.is_empty() || inner.chars().last().is_some_and(char::is_whitespace) {
                return None;
            }
            // Reject currency-like `$5 and $10` where the closing `$` is immediately followed by a digit.
            if bytes.get(offset + 1).is_some_and(u8::is_ascii_digit) {
                return None;
            }
            return Some((inner, offset + 2));
        }
        offset += 1;
    }
    None
}

pub(super) trait MarkdownInlineOutput {
    fn text(&mut self, text: &str, range: Range<usize>, style: &InlineStyle);

    fn substituted(&mut self, text: &str, range: Range<usize>, style: &InlineStyle) {
        self.text(text, range, style);
    }

    fn syntax(&mut self, _range: Range<usize>) {}

    fn object(
        &mut self,
        _range: Range<usize>,
        _style: &InlineStyle,
        _object: impl FnOnce() -> InlineObject,
    ) {
    }
}

impl MarkdownInlineOutput for InlineContent {
    fn text(&mut self, text: &str, _range: Range<usize>, style: &InlineStyle) {
        self.push_text(text, style.clone());
    }

    fn object(
        &mut self,
        _range: Range<usize>,
        style: &InlineStyle,
        object: impl FnOnce() -> InlineObject,
    ) {
        self.push_object(object(), style.clone());
    }
}

pub(super) struct SourceMarkdownInline<'a> {
    pub(super) hidden: &'a mut Vec<Range<usize>>,
    pub(super) spans: &'a mut Vec<StyleSpan>,
    pub(super) has_objects: bool,
}

impl MarkdownInlineOutput for SourceMarkdownInline<'_> {
    fn text(&mut self, _text: &str, range: Range<usize>, style: &InlineStyle) {
        if !range.is_empty() && *style != InlineStyle::default() {
            if let Some(last) = self.spans.last_mut()
                && last.range.end == range.start
                && last.style == *style
            {
                last.range.end = range.end;
            } else {
                self.spans.push(StyleSpan {
                    range,
                    style: style.clone(),
                });
            }
        }
    }

    fn substituted(&mut self, _text: &str, _range: Range<usize>, _style: &InlineStyle) {
        self.has_objects = true;
    }

    fn syntax(&mut self, range: Range<usize>) {
        if !range.is_empty() {
            self.hidden.push(range);
        }
    }

    fn object(
        &mut self,
        _range: Range<usize>,
        _style: &InlineStyle,
        _object: impl FnOnce() -> InlineObject,
    ) {
        self.has_objects = true;
    }
}

struct MappedMarkdownInline<'a> {
    raw: &'a str,
    from: usize,
    content: InlineContent,
    hidden: Vec<Range<usize>>,
    objects: Vec<SourceChange>,
}

impl MappedMarkdownInline<'_> {
    pub(super) fn append_gap(&mut self, end: usize) {
        self.content
            .push_text(&self.raw[self.from..end], InlineStyle::default());
        self.from = end;
    }
}

impl MarkdownInlineOutput for MappedMarkdownInline<'_> {
    fn text(&mut self, text: &str, range: Range<usize>, style: &InlineStyle) {
        self.append_gap(range.start);
        self.content.push_text(text, style.clone());
        self.from = range.end;
    }

    fn substituted(&mut self, text: &str, range: Range<usize>, style: &InlineStyle) {
        self.append_gap(range.start);
        let start = self.content.len();
        self.content.push_text(text, style.clone());
        self.from = range.end;
        self.objects.push(SourceChange {
            old: range,
            new: start..self.content.len(),
        });
    }

    fn syntax(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        self.append_gap(range.start);
        let start = self.content.len();
        self.append_gap(range.end);
        self.hidden.push(start..self.content.len());
    }

    fn object(
        &mut self,
        range: Range<usize>,
        style: &InlineStyle,
        object: impl FnOnce() -> InlineObject,
    ) {
        self.append_gap(range.start);
        let start = self.content.len();
        self.content.push_object(object(), style.clone());
        self.from = range.end;
        self.objects.push(SourceChange {
            old: range,
            new: start..self.content.len(),
        });
    }
}

pub(super) fn project_source_inline(
    text: &str,
    body: Range<usize>,
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
    mapping: &mut SourceTextMap,
) -> InlineContent {
    let mut inline = MappedMarkdownInline {
        raw: text,
        from: 0,
        content: InlineContent::empty(),
        hidden: Vec::new(),
        objects: Vec::new(),
    };
    inline.syntax(0..body.start);
    parse_markdown_inline_into(
        &text[body.clone()],
        body.start,
        &InlineStyle::default(),
        config,
        links,
        &mut inline,
    );
    inline.syntax(body.end..text.len());
    inline.append_gap(text.len());
    mapping.hidden = inline.hidden;
    if !inline.objects.is_empty() {
        // Compose the physical-line substitutions with inline-object/entity substitutions.
        let mut breaks = mapping.substitutions.iter().peekable();
        let mut composed = Vec::with_capacity(mapping.substitutions.len() + inline.objects.len());
        let mut delta: isize = 0;
        let shift =
            |value: usize, offset: isize| -> usize { (value as isize + offset).max(0) as usize };
        for object in inline.objects {
            while let Some(edit) = breaks.next_if(|edit| edit.new.end <= object.old.start) {
                composed.push(SourceChange {
                    old: edit.old.clone(),
                    new: shift(edit.new.start, delta)..shift(edit.new.end, delta),
                });
            }
            let (Some(start), Some(end)) = (
                mapping.source_offset(object.old.start),
                mapping.source_offset(object.old.end),
            ) else {
                continue;
            };
            while breaks
                .next_if(|edit| edit.new.start < object.old.end)
                .is_some()
            {}
            delta += object.new.len() as isize - object.old.len() as isize;
            composed.push(SourceChange {
                old: start..end,
                new: object.new,
            });
        }
        composed.extend(breaks.map(|edit| SourceChange {
            old: edit.old.clone(),
            new: shift(edit.new.start, delta)..shift(edit.new.end, delta),
        }));
        mapping.substitutions = composed;
    }
    inline.content
}

pub(super) fn parse_markdown_inline_into(
    input: &str,
    base: usize,
    active_style: &InlineStyle,
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
    output: &mut impl MarkdownInlineOutput,
) {
    let mut cursor = 0;
    let mut literal_start = 0;
    while let Some(rest) = input.get(cursor..).filter(|rest| !rest.is_empty()) {
        let flush_literal = |output: &mut _, start: usize, end: usize| {
            MarkdownInlineOutput::text(
                output,
                &input[start..end],
                base + start..base + end,
                active_style,
            );
        };
        let offset = base + cursor;
        let prev_char = input
            .get(..cursor)
            .and_then(|before| before.chars().next_back());
        let consumed = if rest.starts_with('\\')
            && let Some(ch) = rest.chars().nth(1)
            && ch.is_ascii_punctuation()
        {
            flush_literal(output, literal_start, cursor);
            output.syntax(offset..offset + 1);
            let end = 1 + ch.len_utf8();
            output.text(&rest[1..end], offset + 1..offset + end, active_style);
            end
        } else if rest.starts_with('&')
            && let Some((decoded, consumed)) = parse_html_entity(rest)
        {
            flush_literal(output, literal_start, cursor);
            output.substituted(&decoded, offset..offset + consumed, active_style);
            consumed
        } else if rest.starts_with('`') {
            if let Some((inner, consumed)) = parse_code_span(rest) {
                flush_literal(output, literal_start, cursor);
                let start = offset + (inner.as_ptr() as usize - rest.as_ptr() as usize);
                let end = start + inner.len();
                output.syntax(offset..start);
                let style = active_style.merge(&InlineStyle::code());
                output.text(inner, start..end, &style);
                output.syntax(end..offset + consumed);
                consumed
            } else {
                // Skip the entire unmatched backtick run as literal text.
                cursor += rest.bytes().take_while(|&byte| byte == b'`').count();
                continue;
            }
        } else if config.math_expressions
            && let Some((math_source, consumed)) = parse_markdown_inline_math(rest)
        {
            flush_literal(output, literal_start, cursor);
            output.object(offset..offset + consumed, active_style, || {
                InlineObject::custom::<InlineEquationSpec>(InlineEquationData::new(math_source))
            });
            consumed
        } else if config.wikilinks && rest.starts_with("![[") {
            // Keep `![[` out of scope as literal text so its inner `[[` is not parsed as a wikilink.
            cursor += 3;
            continue;
        } else if rest.starts_with("![")
            && let Some((alt, target, consumed)) = parse_link_or_image(rest, 2, links)
            && let Ok(asset_id) = ImageAssetId::new(&target.href)
        {
            flush_literal(output, literal_start, cursor);
            output.object(offset..offset + consumed, active_style, || {
                InlineObject::Image {
                    asset_id,
                    alt: alt.to_owned(),
                    width_pt: 0.0,
                    height_pt: 0.0,
                    valign: InlineVAlign::Baseline,
                }
            });
            consumed
        } else if config.wikilinks
            && active_style.link.is_none()
            && rest.starts_with("[[")
            && let Some(parsed) = parse_wikilink(rest)
        {
            flush_literal(output, literal_start, cursor);
            let display_start = offset + parsed.display_range.start;
            let display_end = offset + parsed.display_range.end;
            let style = active_style.merge(&style_with_link(parsed.link_target()));
            output.syntax(offset..display_start);
            output.text(parsed.display, display_start..display_end, &style);
            output.syntax(display_end..offset + parsed.consumed);
            parsed.consumed
        } else if rest.starts_with("[^")
            && let Some((label, consumed)) = parse_footnote_reference(rest)
            && let Some((footnote_object, footnote_style)) =
                resolve_footnote_object(label, active_style, links)
        {
            flush_literal(output, literal_start, cursor);
            output.object(offset..offset + consumed, &footnote_style, || {
                footnote_object
            });
            consumed
        } else if active_style.link.is_none()
            && rest.starts_with('<')
            && let Some((display, target, consumed)) = parse_angle_autolink(rest)
        {
            flush_literal(output, literal_start, cursor);
            let start = offset + 1;
            let end = start + display.len();
            let style = active_style.merge(&style_with_link(target));
            output.syntax(offset..start);
            output.text(display, start..end, &style);
            output.syntax(end..offset + consumed);
            consumed
        } else if let Some((inner, consumed, overlay, literal)) =
            markdown_style_span(rest, prev_char, active_style.link.is_none(), links)
        {
            flush_literal(output, literal_start, cursor);
            let start = offset + (inner.as_ptr() as usize - rest.as_ptr() as usize);
            let end = start + inner.len();
            output.syntax(offset..start);
            let style = active_style.merge(&overlay);
            if literal {
                output.text(inner, start..end, &style);
            } else {
                parse_markdown_inline_into(inner, start, &style, config, links, output);
            }
            output.syntax(end..offset + consumed);
            consumed
        } else if active_style.link.is_none()
            && let Some((display, target, consumed)) = parse_bare_autolink(rest, prev_char)
        {
            flush_literal(output, literal_start, cursor);
            let style = active_style.merge(&style_with_link(target));
            output.text(display, offset..offset + consumed, &style);
            consumed
        } else {
            let Some(character) = rest.chars().next() else {
                break;
            };
            cursor += character.len_utf8();
            continue;
        };
        cursor += consumed;
        literal_start = cursor;
    }
    output.text(
        &input[literal_start..],
        base + literal_start..base + input.len(),
        active_style,
    );
}

fn style_with_link(target: LinkTarget) -> InlineStyle {
    let mut style = InlineStyle::default();
    style.link = Some(target);
    style
}

fn resolve_footnote_object(
    label: &str,
    active_style: &InlineStyle,
    links: &MarkdownLinkContext,
) -> Option<(InlineObject, InlineStyle)> {
    let key = normalize_label(label);
    if let Some(target) = links.footnotes.get(&key) {
        return Some(match *target {
            FootnoteTarget::Anchor(id) => (footnote_reference(id), active_style.clone()),
            FootnoteTarget::Index(index) => {
                let style = if active_style.link.is_none() {
                    active_style.merge(&style_with_link(LinkTarget {
                        href: format!("#fn-{key}"),
                        title: None,
                    }))
                } else {
                    active_style.clone()
                };
                (InlineObject::FootnoteRef { index }, style)
            }
        });
    }
    label
        .parse::<u32>()
        .ok()
        .map(|index| (InlineObject::FootnoteRef { index }, active_style.clone()))
}

fn markdown_style_span<'a>(
    rest: &'a str,
    prev_char: Option<char>,
    allow_links: bool,
    links: &MarkdownLinkContext,
) -> Option<(&'a str, usize, InlineStyle, bool)> {
    if allow_links
        && rest.starts_with('[')
        && let Some((label, target, consumed)) = parse_link_or_image(rest, 1, links)
    {
        return Some((label, consumed, style_with_link(target), false));
    }
    if rest.starts_with('<')
        && let Some((inner, consumed, overlay)) = parse_inline_html_tag(rest)
    {
        return Some((inner, consumed, overlay, false));
    }
    for (marker, overlay) in [
        ("***", InlineStyle::bold().merge(&InlineStyle::italic())),
        ("___", InlineStyle::bold().merge(&InlineStyle::italic())),
        ("**", InlineStyle::bold()),
        ("__", InlineStyle::bold()),
        ("~~", InlineStyle::default().with_strikethrough(true)),
        ("*", InlineStyle::italic()),
        ("_", InlineStyle::italic()),
        ("~", InlineStyle::default().with_strikethrough(true)),
    ] {
        if rest.starts_with(marker)
            && let Some((inner, consumed)) = parse_delimited(rest, marker, prev_char)
        {
            return Some((inner, consumed, overlay, false));
        }
    }
    None
}

fn parse_inline_html_tag(input: &str) -> Option<(&str, usize, InlineStyle)> {
    for (open, close, overlay) in [
        (
            "<u>",
            "</u>",
            InlineStyle::default().with_underline(UnderlineKind::Solid),
        ),
        (
            "<sup>",
            "</sup>",
            InlineStyle::default().with_baseline_shift(BaselineShift::Superscript),
        ),
        (
            "<sub>",
            "</sub>",
            InlineStyle::default().with_baseline_shift(BaselineShift::Subscript),
        ),
    ] {
        if let Some(after_open) = input.strip_prefix(open)
            && let Some(close_pos) = after_open.find(close)
        {
            return Some((
                &after_open[..close_pos],
                open.len() + close_pos + close.len(),
                overlay,
            ));
        }
    }
    None
}
