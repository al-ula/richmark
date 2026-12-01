use super::MarkdownCodecConfig;
use gpui_rich::model::extensions::equation::{InlineEquationData, InlineEquationSpec};
use gpui_rich::model::inline::{
    ImageAssetId, InlineContent, InlineObject, InlineVAlign, StyleSpan,
};
use gpui_rich::model::source::{SourceChange, SourceTextMap};
use gpui_rich::model::style::{BaselineShift, InlineStyle, UnderlineKind};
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
        &mut inline,
    );
    inline.syntax(body.end..text.len());
    inline.append_gap(text.len());
    mapping.hidden = inline.hidden;
    if !inline.objects.is_empty() {
        // Compose the physical-line substitutions with the inline-object substitutions.
        let mut breaks = mapping.substitutions.iter().peekable();
        let mut composed = Vec::with_capacity(mapping.substitutions.len() + inline.objects.len());
        let mut removed = 0;
        for object in inline.objects {
            while let Some(edit) = breaks.next_if(|edit| edit.new.end <= object.old.start) {
                composed.push(SourceChange {
                    old: edit.old.clone(),
                    new: edit.new.start - removed..edit.new.end - removed,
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
            removed += object.old.len() - object.new.len();
            composed.push(SourceChange {
                old: start..end,
                new: object.new,
            });
        }
        composed.extend(breaks.map(|edit| SourceChange {
            old: edit.old.clone(),
            new: edit.new.start - removed..edit.new.end - removed,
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
        let consumed = if rest.starts_with('\\')
            && let Some(ch) = rest.chars().nth(1)
        {
            flush_literal(output, literal_start, cursor);
            output.syntax(offset..offset + 1);
            let end = 1 + ch.len_utf8();
            output.text(&rest[1..end], offset + 1..offset + end, active_style);
            end
        } else if config.math_expressions
            && let Some((math_source, consumed)) = parse_markdown_inline_math(rest)
        {
            flush_literal(output, literal_start, cursor);
            output.object(offset..offset + consumed, active_style, || {
                InlineObject::custom::<InlineEquationSpec>(InlineEquationData::new(math_source))
            });
            consumed
        } else if rest.starts_with("![")
            && let Some((alt, src, consumed)) = parse_md_link_or_image(rest, 2)
            && let Ok(asset_id) = ImageAssetId::new(src)
        {
            flush_literal(output, literal_start, cursor);
            output.object(offset..offset + consumed, active_style, || {
                InlineObject::Image {
                    asset_id,
                    alt: alt.to_owned(),
                    width_pt: 240.0,
                    height_pt: 150.0,
                    valign: InlineVAlign::Baseline,
                }
            });
            consumed
        } else if let Some(footnote) = rest.strip_prefix("[^")
            && let Some(close) = footnote.find(']')
            && let Ok(index) = footnote[..close].parse::<u32>()
        {
            flush_literal(output, literal_start, cursor);
            output.object(offset..offset + close + 3, active_style, || {
                InlineObject::FootnoteRef { index }
            });
            close + 3
        } else if let Some((inner, consumed, overlay, literal)) = markdown_style_span(rest) {
            flush_literal(output, literal_start, cursor);
            let start = offset + (inner.as_ptr() as usize - rest.as_ptr() as usize);
            let end = start + inner.len();
            output.syntax(offset..start);
            let style = active_style.merge(&overlay);
            if literal {
                output.text(inner, start..end, &style);
            } else {
                parse_markdown_inline_into(inner, start, &style, config, output);
            }
            output.syntax(end..offset + consumed);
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

fn markdown_style_span(rest: &str) -> Option<(&str, usize, InlineStyle, bool)> {
    if let Some(tail) = rest.strip_prefix('`')
        && let Some(close) = tail.find('`')
    {
        return Some((&tail[..close], close + 2, InlineStyle::code(), true));
    }
    if rest.starts_with('[')
        && let Some((label, href, consumed)) = parse_md_link_or_image(rest, 1)
    {
        return Some((
            label,
            consumed,
            InlineStyle::default().with_link(href),
            false,
        ));
    }
    if rest.starts_with('<')
        && let Some((inner, consumed, overlay)) = parse_inline_html_tag(rest)
    {
        return Some((inner, consumed, overlay, false));
    }
    let (marker, overlay) = if rest.starts_with("**") || rest.starts_with("__") {
        (&rest[..2], InlineStyle::bold())
    } else if rest.starts_with("~~") {
        ("~~", InlineStyle::default().with_strikethrough(true))
    } else if rest.starts_with(['*', '_']) {
        (&rest[..1], InlineStyle::italic())
    } else {
        return None;
    };
    let (inner, consumed) = parse_delimited(rest, marker)?;
    Some((inner, consumed, overlay, false))
}

fn parse_delimited<'a>(input: &'a str, marker: &str) -> Option<(&'a str, usize)> {
    let after_open = input.strip_prefix(marker)?;
    if after_open.is_empty() || after_open.starts_with(' ') {
        return None;
    }
    let close_pos = after_open.find(marker)?;
    if close_pos == 0 {
        return None;
    }
    let inner = &after_open[..close_pos];
    if inner.ends_with(' ') {
        return None;
    }
    Some((inner, marker.len() + close_pos + marker.len()))
}

fn parse_md_link_or_image(input: &str, open_len: usize) -> Option<(&str, &str, usize)> {
    let after_open = input.get(open_len..)?;
    let close_bracket = after_open.find(']')?;
    let label = &after_open[..close_bracket];
    let after_bracket = after_open.get(close_bracket + 1..)?;
    let after_paren = after_bracket.strip_prefix('(')?;
    let close_paren = after_paren.find(')')?;
    let target = after_paren[..close_paren].trim();
    if target.is_empty()
        || target
            .get(..11)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("javascript:"))
    {
        return None;
    }
    let consumed = open_len + close_bracket + 1 + 1 + close_paren + 1;
    Some((label, target, consumed))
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
