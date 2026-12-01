//! Pure-Rust SVG label extraction and Mermaid source label rewriting for direct inline editing.

use std::collections::HashMap;
use std::ops::Range;

/// Root SVG coordinate space (`viewBox="x y width height"`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgViewBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl SvgViewBox {
    /// Creates a `viewBox` with positive finite dimensions, falling back to `1.0` when needed.
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
            width: if width.is_finite() && width > 0.0 {
                width
            } else {
                1.0
            },
            height: if height.is_finite() && height > 0.0 {
                height
            } else {
                1.0
            },
        }
    }
}

/// Text label located inside a compiled Mermaid SVG document.
#[derive(Clone, Debug, PartialEq)]
pub struct MermaidSvgLabel {
    /// Plain display text extracted from the SVG label.
    pub text: String,
    /// Zero-based occurrence index among labels sharing the same normalized text.
    pub occurrence: usize,
    /// Bounding box X coordinate in root SVG `viewBox` space.
    pub x: f32,
    /// Bounding box Y coordinate in root SVG `viewBox` space.
    pub y: f32,
    /// Bounding box width in root SVG `viewBox` space.
    pub width: f32,
    /// Bounding box height in root SVG `viewBox` space.
    pub height: f32,
}

/// Editable source location matched to a rendered Mermaid diagram label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MermaidLabelMatch {
    /// Byte range in the original Mermaid source string that will be replaced.
    pub byte_range: Range<usize>,
    /// Unescaped display text used to seed an inline label editor.
    pub display_text: String,
    kind: LabelSpanKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LabelSpanKind {
    UnquotedBracket,
    QuotedString,
    UnquotedPipe,
    InlineArrow,
    PlainLineTail,
    BareFlowchartNode,
    BareSequenceParticipant,
}

#[derive(Clone, Debug)]
struct CandidateSpan {
    byte_range: Range<usize>,
    display_text: String,
    kind: LabelSpanKind,
    priority: u8,
}

/// Parses the root `<svg>` `viewBox` `(x, y, width, height)`, falling back to `width` and `height`
/// attributes at `(0, 0)` when `viewBox` is absent.
pub fn parse_svg_view_box(svg: &str) -> Option<SvgViewBox> {
    let open_start = find_svg_open_tag(svg)?;
    let tail = svg.get(open_start..)?;
    let open_end = tail.find('>')?;
    let header = tail.get(..open_end)?;

    if let Some(view_box) = extract_xml_attribute(header, "viewBox")
        && let Some(parsed) = parse_view_box_rect(view_box)
    {
        return Some(parsed);
    }

    let width = extract_xml_attribute(header, "width").and_then(parse_svg_length_px)?;
    let height = extract_xml_attribute(header, "height").and_then(parse_svg_length_px)?;
    Some(SvgViewBox::new(0.0, 0.0, width, height))
}

/// Extracts positioned text labels from a compiled Mermaid SVG document in `viewBox` coordinates.
pub fn extract_svg_labels(
    svg: &str,
    fallback_width: f32,
    fallback_height: f32,
) -> (SvgViewBox, Vec<MermaidSvgLabel>) {
    let view_box = parse_svg_view_box(svg)
        .unwrap_or_else(|| SvgViewBox::new(0.0, 0.0, fallback_width, fallback_height));

    enum RawLabelItem {
        Direct(MermaidSvgLabel),
        UseRef {
            href_id: String,
            use_x: f32,
            use_y: f32,
            transform: Affine2D,
        },
    }

    let mut raw_items: Vec<RawLabelItem> = Vec::new();
    let mut defs_templates: HashMap<String, DefsLabelTemplate> = HashMap::new();
    let mut stack: Vec<ElementFrame> = Vec::new();
    let mut active_fallback: Option<FallbackCollector> = None;
    let mut active_defs_group: Option<DefsGroupCollector> = None;
    let mut active_text: Option<NativeTextCollector> = None;

    let bytes = svg.as_bytes();
    let mut cursor = 0usize;
    let mut root_svg_seen = false;

    while cursor < bytes.len() {
        let Some(rel_lt) = svg.get(cursor..).and_then(|slice| slice.find('<')) else {
            break;
        };
        let lt = cursor + rel_lt;

        if lt > cursor
            && let Some(chunk) = svg.get(cursor..lt)
        {
            if let Some(collector) = active_defs_group.as_mut() {
                if collector.in_text_depth > 0 {
                    collector.current_line.push_str(&decode_xml_entities(chunk));
                }
            } else if let Some(collector) = active_fallback.as_mut() {
                if collector.in_text_depth > 0 {
                    collector.current_line.push_str(&decode_xml_entities(chunk));
                }
            } else if let Some(collector) = active_text.as_mut() {
                collector.push_chunk(&decode_xml_entities(chunk));
            }
        }

        let rest = svg.get(lt..).unwrap_or_default();
        if rest.starts_with("<!--") {
            if let Some(end) = rest.find("-->") {
                cursor = lt + end + 3;
                continue;
            }
            break;
        }
        if rest.starts_with("<![CDATA[") {
            if let Some(end) = rest.find("]]>") {
                let cdata = rest.get(9..end).unwrap_or_default();
                if let Some(collector) = active_defs_group.as_mut() {
                    if collector.in_text_depth > 0 {
                        collector.current_line.push_str(cdata);
                    }
                } else if let Some(collector) = active_fallback.as_mut() {
                    if collector.in_text_depth > 0 {
                        collector.current_line.push_str(cdata);
                    }
                } else if let Some(collector) = active_text.as_mut() {
                    collector.push_chunk(cdata);
                }
                cursor = lt + end + 3;
                continue;
            }
            break;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            if let Some(end) = find_tag_end(svg, lt) {
                cursor = end + 1;
                continue;
            }
            break;
        }

        let Some(tag_end) = find_tag_end(svg, lt) else {
            break;
        };
        let raw_tag = svg.get(lt..=tag_end).unwrap_or_default();
        cursor = tag_end + 1;

        if raw_tag.starts_with("</") {
            let closing_name = parse_tag_name(raw_tag.get(2..).unwrap_or_default());
            if let Some(collector) = active_defs_group.as_mut()
                && closing_name.eq_ignore_ascii_case("text")
                && collector.in_text_depth > 0
            {
                collector.in_text_depth -= 1;
                if collector.in_text_depth == 0 {
                    let line = std::mem::take(&mut collector.current_line);
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        collector.lines.push(trimmed.to_owned());
                    }
                }
            } else if let Some(collector) = active_fallback.as_mut()
                && closing_name.eq_ignore_ascii_case("text")
                && collector.in_text_depth > 0
            {
                collector.in_text_depth -= 1;
                if collector.in_text_depth == 0 {
                    let line = std::mem::take(&mut collector.current_line);
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        collector.lines.push(trimmed.to_owned());
                    }
                }
            }

            if let Some(collector) = active_text.as_mut()
                && closing_name.eq_ignore_ascii_case("tspan")
            {
                collector.finish_tspan();
            }

            let popped = pop_matching_frame(&mut stack, closing_name);
            if let Some(frame) = popped {
                if frame.is_defs_label_group
                    && let Some(collector) = active_defs_group.take()
                    && let Some((id, template)) = collector.finish()
                {
                    defs_templates.insert(id, template);
                }
                if frame.is_fallback_group
                    && let Some(collector) = active_fallback.take()
                    && let Some(label) = collector.finish()
                {
                    raw_items.push(RawLabelItem::Direct(label));
                }
                if frame.is_native_text
                    && let Some(collector) = active_text.take()
                    && let Some(label) = collector.finish()
                {
                    raw_items.push(RawLabelItem::Direct(label));
                }
            }
            continue;
        }

        let self_closing = raw_tag.ends_with("/>");
        let inner_header = raw_tag
            .get(
                1..raw_tag
                    .len()
                    .saturating_sub(if self_closing { 2 } else { 1 }),
            )
            .unwrap_or_default();
        let tag_name = parse_tag_name(inner_header);
        if tag_name.is_empty() {
            continue;
        }

        if tag_name.eq_ignore_ascii_case("style") && !self_closing {
            if let Some(close_rel) =
                find_ascii_case_insensitive(svg.get(cursor..).unwrap_or_default(), "</style>")
            {
                cursor += close_rel + "</style>".len();
            }
            continue;
        }

        let parent_transform = stack
            .last()
            .map(|frame| frame.transform)
            .unwrap_or(Affine2D::IDENTITY);
        let parent_font_size = stack.last().map(|frame| frame.font_size).unwrap_or(16.0);
        let parent_skip = stack.last().is_some_and(|frame| frame.skip_subtree);
        let parent_in_defs = stack.last().is_some_and(|frame| frame.in_defs);

        let in_defs = parent_in_defs || tag_name.eq_ignore_ascii_case("defs");
        let is_skipped_tag = matches!(
            tag_name.to_ascii_lowercase().as_str(),
            "defs" | "style" | "title" | "desc" | "metadata" | "clippath" | "mask" | "marker"
        );
        let skip_subtree = parent_skip || is_skipped_tag;

        let local_transform = parse_element_transform(inner_header, tag_name, root_svg_seen);
        let combined_transform = parent_transform.multiply(local_transform);
        let font_size = parse_element_font_size(inner_header).unwrap_or(parent_font_size);

        if tag_name.eq_ignore_ascii_case("svg") {
            if !root_svg_seen {
                root_svg_seen = true;
            } else if let Some(collector) = active_defs_group.as_mut()
                && collector.rect.is_none()
            {
                let x = extract_xml_attribute(inner_header, "x")
                    .and_then(parse_svg_number)
                    .unwrap_or(0.0);
                let y = extract_xml_attribute(inner_header, "y")
                    .and_then(parse_svg_number)
                    .unwrap_or(0.0);
                let width = extract_xml_attribute(inner_header, "width")
                    .and_then(parse_svg_length_px)
                    .unwrap_or(0.0);
                let height = extract_xml_attribute(inner_header, "height")
                    .and_then(parse_svg_length_px)
                    .unwrap_or(0.0);
                if width > 0.0 && height > 0.0 {
                    collector.rect = Some((x, y, width, height));
                }
            } else if let Some(collector) = active_fallback.as_mut()
                && collector.rect.is_none()
            {
                let x = extract_xml_attribute(inner_header, "x")
                    .and_then(parse_svg_number)
                    .unwrap_or(0.0);
                let y = extract_xml_attribute(inner_header, "y")
                    .and_then(parse_svg_number)
                    .unwrap_or(0.0);
                let width = extract_xml_attribute(inner_header, "width")
                    .and_then(parse_svg_length_px)
                    .unwrap_or(0.0);
                let height = extract_xml_attribute(inner_header, "height")
                    .and_then(parse_svg_length_px)
                    .unwrap_or(0.0);
                if width > 0.0 && height > 0.0 {
                    collector.rect = Some(parent_transform.transform_rect(x, y, width, height));
                }
            }
        }

        // Capture isolated label templates emitted by merman inside `<defs><g id="...">`.
        let is_defs_label_group = in_defs
            && !self_closing
            && active_defs_group.is_none()
            && tag_name.eq_ignore_ascii_case("g")
            && extract_xml_attribute(inner_header, "id").is_some();

        if is_defs_label_group && let Some(id) = extract_xml_attribute(inner_header, "id") {
            active_defs_group = Some(DefsGroupCollector {
                id: id.to_owned(),
                rect: None,
                lines: Vec::new(),
                current_line: String::new(),
                in_text_depth: 0,
            });
        } else if let Some(collector) = active_defs_group.as_mut()
            && !self_closing
            && tag_name.eq_ignore_ascii_case("text")
        {
            collector.in_text_depth += 1;
        }

        if !skip_subtree && tag_name.eq_ignore_ascii_case("use") {
            let href = extract_xml_attribute(inner_header, "href")
                .or_else(|| extract_xml_attribute(inner_header, "xlink:href"));
            if let Some(target_id) = href.and_then(|value| value.strip_prefix('#')) {
                let use_x = extract_xml_attribute(inner_header, "x")
                    .and_then(parse_svg_number)
                    .unwrap_or(0.0);
                let use_y = extract_xml_attribute(inner_header, "y")
                    .and_then(parse_svg_number)
                    .unwrap_or(0.0);
                raw_items.push(RawLabelItem::UseRef {
                    href_id: target_id.to_owned(),
                    use_x,
                    use_y,
                    transform: combined_transform,
                });
            }
        }

        let is_fallback_group = !skip_subtree
            && !self_closing
            && active_fallback.is_none()
            && tag_name.eq_ignore_ascii_case("g")
            && extract_xml_attribute(inner_header, "data-merman-foreignobject")
                .is_some_and(|value| value.eq_ignore_ascii_case("fallback"));

        if is_fallback_group {
            active_fallback = Some(FallbackCollector::default());
        } else if let Some(collector) = active_fallback.as_mut()
            && !self_closing
            && tag_name.eq_ignore_ascii_case("text")
        {
            collector.in_text_depth += 1;
        }

        let is_native_text = !skip_subtree
            && !self_closing
            && active_fallback.is_none()
            && active_text.is_none()
            && tag_name.eq_ignore_ascii_case("text");

        if is_native_text {
            let x = extract_xml_attribute(inner_header, "x")
                .and_then(parse_svg_number)
                .unwrap_or(0.0);
            let y = extract_xml_attribute(inner_header, "y")
                .and_then(parse_svg_number)
                .unwrap_or(0.0);
            let anchor = extract_style_or_attr(inner_header, "text-anchor")
                .map(|value| TextAnchor::parse(&value))
                .unwrap_or(TextAnchor::Start);
            let baseline = extract_style_or_attr(inner_header, "dominant-baseline")
                .or_else(|| extract_style_or_attr(inner_header, "alignment-baseline"))
                .map(|value| DominantBaseline::parse(&value))
                .unwrap_or(DominantBaseline::Alphabetic);
            active_text = Some(NativeTextCollector::new(
                x,
                y,
                font_size,
                anchor,
                baseline,
                combined_transform,
            ));
        } else if let Some(collector) = active_text.as_mut()
            && tag_name.eq_ignore_ascii_case("tspan")
        {
            let tspan_x = extract_xml_attribute(inner_header, "x").and_then(parse_svg_number);
            let tspan_y = extract_xml_attribute(inner_header, "y").and_then(parse_svg_number);
            let tspan_dy = extract_xml_attribute(inner_header, "dy").and_then(parse_svg_dy);
            collector.start_tspan(tspan_x, tspan_y, tspan_dy, self_closing);
        }

        if !self_closing {
            stack.push(ElementFrame {
                tag_name: tag_name.to_owned(),
                transform: combined_transform,
                font_size,
                skip_subtree,
                in_defs,
                is_defs_label_group,
                is_fallback_group,
                is_native_text,
            });
        }
    }

    let mut labels = Vec::with_capacity(raw_items.len());
    for item in raw_items {
        match item {
            RawLabelItem::Direct(label) => labels.push(label),
            RawLabelItem::UseRef {
                href_id,
                use_x,
                use_y,
                transform,
            } => {
                if let Some(template) = defs_templates.get(&href_id) {
                    let (x, y, width, height) = transform.transform_rect(
                        use_x + template.x,
                        use_y + template.y,
                        template.width,
                        template.height,
                    );
                    if x.is_finite()
                        && y.is_finite()
                        && width.is_finite()
                        && height.is_finite()
                        && width > 0.0
                        && height > 0.0
                    {
                        labels.push(MermaidSvgLabel {
                            text: template.text.clone(),
                            occurrence: 0,
                            x,
                            y,
                            width,
                            height,
                        });
                    }
                }
            }
        }
    }

    let mut counts: HashMap<String, usize> = HashMap::new();
    for label in &mut labels {
        let normalized = normalize_label_text(&label.text);
        let entry = counts.entry(normalized).or_insert(0);
        label.occurrence = *entry;
        *entry += 1;
    }

    (view_box, labels)
}

mod source_candidates;
pub use source_candidates::{
    find_editable_mermaid_label, normalize_label_text, replace_mermaid_label,
};

mod flowchart_labels;
use flowchart_labels::{
    Affine2D, find_ascii_word_separator, find_unquoted_char, match_br_tag,
    push_maybe_quoted_candidate, push_plain_candidate, scan_bare_flowchart_nodes,
    scan_bracket_labels, scan_inline_arrow_labels, scan_pipe_edge_labels, tail_after_keyword,
    unescape_mermaid_label,
};

mod svg_collectors;
use svg_collectors::{
    DefsGroupCollector, DefsLabelTemplate, DominantBaseline, ElementFrame, FallbackCollector,
    NativeTextCollector, TextAnchor, extract_style_or_attr, find_ascii_case_insensitive,
    parse_element_font_size, parse_element_transform, pop_matching_frame,
};

mod xml_attributes;
use xml_attributes::{
    decode_xml_entities, extract_css_property, extract_xml_attribute, find_svg_open_tag,
    find_tag_end, parse_svg_dy, parse_svg_length_px, parse_svg_number, parse_tag_name,
    parse_view_box_rect,
};
