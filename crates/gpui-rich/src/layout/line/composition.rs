use super::*;

/// Shapes and wraps an [`InlineContent`] paragraph into a [`ParagraphLayout`] within `max_width`.
pub fn layout_paragraph<S: TextShaper>(
    content: &InlineContent,
    block_style: &BlockStyle,
    sheet: &StyleSheet,
    config: &DocumentLayoutConfig,
    max_width: f32,
    zoom: f32,
    shaper: &mut S,
) -> ParagraphLayout<S::Backend> {
    layout_paragraph_for_block(
        None,
        content,
        block_style,
        sheet,
        config,
        max_width,
        zoom,
        shaper,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_paragraph_for_block<S: TextShaper>(
    block_id: Option<BlockId>,
    content: &InlineContent,
    block_style: &BlockStyle,
    sheet: &StyleSheet,
    config: &DocumentLayoutConfig,
    max_width: f32,
    zoom: f32,
    shaper: &mut S,
) -> ParagraphLayout<S::Backend> {
    let base_text = block_style.resolved_base_text(sheet, &config.default_style);
    let base_font_px = pt_to_px(base_text.font_size_pt, zoom).max(1.0);
    let line_height_spec = block_style.resolved_line_height(sheet);
    let indent_start = pt_to_px(block_style.indent_start_pt, zoom);
    let indent_end = pt_to_px(block_style.indent_end_pt, zoom);
    let first_line_indent = pt_to_px(block_style.first_line_indent_pt, zoom);
    let default_tab_px = pt_to_px(config.default_tab_interval_pt, zoom).max(8.0);

    if content.is_empty() {
        let default_probe = shaper.shape_segment(
            " ",
            base_font_px,
            &[ShaperRunSpec::from_resolved(1, &base_text)],
        );
        let default_ascent = default_probe.ascent.max(base_font_px * 0.75);
        let default_descent = default_probe.descent.max(base_font_px * 0.25);
        let natural = default_ascent + default_descent;
        let lh = resolve_line_height(line_height_spec, natural, natural, zoom);
        let half_leading = ((lh - natural) * 0.5).max(0.0);
        let line_x = (indent_start + first_line_indent).max(0.0);
        let avail = (max_width - line_x - indent_end).max(1.0);
        return ParagraphLayout {
            width: max_width,
            height: lh,
            lines: vec![VisualLine {
                doc_range: 0..0,
                rect: Rect::new(line_x, 0.0, avail, lh),
                baseline_y: half_leading + default_ascent,
                ascent: default_ascent,
                descent: default_descent,
                soft_wrapped: false,
                base_direction_rtl: block_style.direction == TextDirection::Rtl,
                fragments: Vec::new(),
            }],
            hidden_ranges: Vec::new(),
        };
    }

    // 0. Analyze UAX #9 BiDi levels (fast-pathed to zero allocations for ASCII LTR).
    let bidi = ParagraphBidi::analyze(&content.text, block_style.direction, content.is_ascii);

    // 1. Itemize into ShapedItems (batched by uniform font_size + baseline_shift + bidi_level).
    let first_line_available_width =
        (max_width - (indent_start + first_line_indent).max(0.0) - indent_end).max(1.0);
    let items = itemize_and_shape(
        block_id,
        content,
        &base_text,
        &bidi,
        first_line_available_width,
        zoom,
        shaper,
    );

    // Reuse base-sized shaped text metrics when present; only shape a `" "` probe as a fallback.
    let (default_ascent, default_descent) = items
        .iter()
        .find_map(|item| match item {
            ShapedItem::Text {
                font_size_px,
                baseline_shift_px,
                segment,
                ..
            } if (*font_size_px - base_font_px).abs() < 0.01 && baseline_shift_px.abs() < 0.01 => {
                Some((
                    segment.ascent.max(base_font_px * 0.75),
                    segment.descent.max(base_font_px * 0.25),
                ))
            }
            _ => None,
        })
        .unwrap_or_else(|| {
            let probe = shaper.shape_segment(
                " ",
                base_font_px,
                &[ShaperRunSpec::from_resolved(1, &base_text)],
            );
            (
                probe.ascent.max(base_font_px * 0.75),
                probe.descent.max(base_font_px * 0.25),
            )
        });
    // 2. Collect UAX #14 break points plus forced breaks around tabs, hard breaks, and U+FFFC.
    let mut break_points: Vec<usize> = linebreaks(&content.text)
        .map(|(offset, _)| offset)
        .filter(|&o| o > 0 && o <= content.text.len())
        .collect();
    for item in &items {
        let r = item.doc_range();
        match item {
            ShapedItem::Tab { .. }
            | ShapedItem::HardBreak { .. }
            | ShapedItem::InlineBox { .. } => {
                if r.start > 0 {
                    break_points.push(r.start);
                }
                break_points.push(r.end);
            }
            ShapedItem::Text { .. } => {}
        }
    }
    break_points.push(content.text.len());
    break_points.sort_unstable();
    break_points.dedup();

    // 3. Greedy line breaking with glyph slicing and emergency grapheme fallback.
    type RawVisualLine<B> = (Range<usize>, bool, Vec<LineFragment<B>>);
    let mut raw_lines: Vec<RawVisualLine<S::Backend>> = Vec::new();
    let mut cur_frags: Vec<LineFragment<S::Backend>> = Vec::new();
    let mut cur_x = 0.0f32;
    let mut cur_line_start = 0usize;
    let mut line_index = 0usize;

    let line_available_width = |idx: usize| -> f32 {
        let start = if idx == 0 {
            (indent_start + first_line_indent).max(0.0)
        } else {
            indent_start.max(0.0)
        };
        (max_width - start - indent_end).max(24.0)
    };

    let mut chunk_start = 0usize;
    for &chunk_end in &break_points {
        if chunk_end <= chunk_start {
            continue;
        }
        let slice_text = &content.text[chunk_start..chunk_end];

        // Explicit newline (`\n`) ends the current visual line.
        if slice_text == "\n" {
            raw_lines.push((
                cur_line_start..chunk_start,
                false,
                std::mem::take(&mut cur_frags),
            ));
            line_index += 1;
            cur_x = 0.0;
            cur_line_start = chunk_end;
            chunk_start = chunk_end;
            continue;
        }

        // Tab stop fragment.
        if slice_text == "\t" {
            let line_start_x = if line_index == 0 {
                (indent_start + first_line_indent).max(0.0)
            } else {
                indent_start.max(0.0)
            };
            let abs_x = line_start_x + cur_x;
            let next_tab_x = next_tab_stop(abs_x, &block_style.tab_stops, default_tab_px, zoom);
            let tab_w = (next_tab_x - abs_x).max(4.0);
            cur_frags.push(LineFragment::Tab(TabFragment {
                doc_range: chunk_start..chunk_end,
                x: cur_x,
                width: tab_w,
            }));
            cur_x += tab_w;
            chunk_start = chunk_end;
            continue;
        }

        let trimmed_end = chunk_start + slice_text.trim_end_matches(' ').len();
        let chunk_visible_w = measure_items_range_width(&items, chunk_start..trimmed_end);

        let avail = line_available_width(line_index);
        if !cur_frags.is_empty() && cur_x + chunk_visible_w > avail + 0.01 {
            raw_lines.push((
                cur_line_start..chunk_start,
                true,
                std::mem::take(&mut cur_frags),
            ));
            line_index += 1;
            cur_x = 0.0;
            cur_line_start = chunk_start;
        }

        let avail_now = line_available_width(line_index);
        if cur_frags.is_empty() && chunk_visible_w > avail_now + 0.01 {
            // Emergency grapheme-cluster break via binary search over cumulative measured width.
            let graphemes: Vec<(usize, usize)> = content.text[chunk_start..chunk_end]
                .grapheme_indices(true)
                .map(|(rel, cluster)| (chunk_start + rel, chunk_start + rel + cluster.len()))
                .collect();
            let mut g_idx = 0usize;
            while g_idx < graphemes.len() {
                let g_start = graphemes[g_idx].0;
                let line_avail = line_available_width(line_index);
                if measure_items_range_width(&items, g_start..chunk_end) <= line_avail + 0.01 {
                    let tail = slice_items_range(&items, g_start..chunk_end);
                    append_positioned_fragments(&mut cur_frags, &mut cur_x, tail);
                    break;
                }
                let mut low = g_idx + 1;
                let mut high = graphemes.len();
                while low < high {
                    let mid = low + (high - low) / 2;
                    let cand_end = graphemes[mid].0;
                    if measure_items_range_width(&items, g_start..cand_end) <= line_avail + 0.01 {
                        low = mid + 1;
                    } else {
                        high = mid;
                    }
                }
                let break_idx = (low - 1).max(g_idx + 1).min(graphemes.len());
                let prev_end = if break_idx < graphemes.len() {
                    graphemes[break_idx].0
                } else {
                    chunk_end
                };
                let frags = slice_items_range(&items, g_start..prev_end);
                append_positioned_fragments(&mut cur_frags, &mut cur_x, frags);
                if prev_end < chunk_end {
                    raw_lines.push((
                        cur_line_start..prev_end,
                        true,
                        std::mem::take(&mut cur_frags),
                    ));
                    line_index += 1;
                    cur_x = 0.0;
                    cur_line_start = prev_end;
                }
                g_idx = break_idx;
            }
        } else {
            let chunk_frags = slice_items_range(&items, chunk_start..chunk_end);
            append_positioned_fragments(&mut cur_frags, &mut cur_x, chunk_frags);
        }

        chunk_start = chunk_end;
    }

    // Flush the final line (also emits an empty trailing line if text ended with '\n').
    if !cur_frags.is_empty() || content.text.ends_with('\n') || raw_lines.is_empty() {
        raw_lines.push((cur_line_start..content.text.len(), false, cur_frags));
    }

    // 4. Compute shared baselines, line heights, alignment, and justification.
    let mut y = 0.0f32;
    let mut visual_lines = Vec::with_capacity(raw_lines.len());

    for (idx, (doc_range, soft_wrapped, mut fragments)) in raw_lines.into_iter().enumerate() {
        let start_x = if idx == 0 {
            (indent_start + first_line_indent).max(0.0)
        } else {
            indent_start.max(0.0)
        };
        let avail = (max_width - start_x - indent_end).max(24.0);

        let (mut max_ascent, mut max_descent) = if fragments.is_empty() {
            (default_ascent, default_descent)
        } else {
            (0.0f32, 0.0f32)
        };
        let mut text_max_ascent = 0.0f32;
        let mut text_max_descent = 0.0f32;

        for frag in &fragments {
            match frag {
                LineFragment::Text(t) => {
                    let ascent = t.ascent + t.baseline_shift_px;
                    let descent = t.descent - t.baseline_shift_px;
                    max_ascent = max_ascent.max(ascent);
                    max_descent = max_descent.max(descent);
                    text_max_ascent = text_max_ascent.max(ascent);
                    text_max_descent = text_max_descent.max(descent);
                }
                LineFragment::InlineBox(b) => match b.valign {
                    InlineVAlign::Baseline => {
                        let clamped_depth = b.depth.clamp(0.0, b.height);
                        let box_ascent = (b.height - clamped_depth).max(0.0);
                        max_ascent = max_ascent.max(box_ascent);
                        max_descent = max_descent.max(clamped_depth);
                    }
                    InlineVAlign::Middle => {
                        let half = b.height * 0.5;
                        max_ascent = max_ascent.max(half + default_ascent * 0.35);
                        max_descent = max_descent.max((half - default_ascent * 0.35).max(0.0));
                    }
                    InlineVAlign::Bottom => {
                        max_ascent = max_ascent.max((b.height - default_descent).max(0.0));
                        max_descent = max_descent.max(default_descent);
                    }
                },
                LineFragment::Tab(_) => {
                    max_ascent = max_ascent.max(default_ascent);
                    max_descent = max_descent.max(default_descent);
                    text_max_ascent = text_max_ascent.max(default_ascent);
                    text_max_descent = text_max_descent.max(default_descent);
                }
            }
        }
        max_ascent = max_ascent.max(default_ascent * 0.5);
        max_descent = max_descent.max(default_descent * 0.5);
        // Scale line-height multipliers against text metrics so tall inline embeds do not
        // accumulate proportional empty leading above and below.
        let text_natural = if text_max_ascent > 0.0 || text_max_descent > 0.0 {
            text_max_ascent.max(default_ascent * 0.5) + text_max_descent.max(default_descent * 0.5)
        } else {
            default_ascent + default_descent
        };

        let natural = max_ascent + max_descent;
        let lh = resolve_line_height(line_height_spec, text_natural, natural, zoom);
        let half_leading = ((lh - natural) * 0.5).max(0.0);
        let baseline_y = y + half_leading + max_ascent;

        // Visible width excludes trailing ASCII spaces on soft-wrapped lines (computed in logical order).
        let visible_width = compute_visible_line_width(&fragments, &content.text, soft_wrapped);

        // Apply UAX #9 L1 + L2 visual reordering when the paragraph contains RTL runs or RTL base direction.
        if bidi.has_rtl && fragments.len() > 1 {
            reorder_visual_line_fragments(&mut fragments, &content.text, &bidi);
        }

        let resolved_align = block_style.resolved_align(sheet);
        let effective_align = if bidi.base_rtl && resolved_align == TextAlign::Left {
            TextAlign::Right
        } else {
            resolved_align
        };

        let x_offset = match effective_align {
            TextAlign::Left => start_x,
            TextAlign::Center => start_x + ((avail - visible_width) * 0.5).max(0.0),
            TextAlign::Right => start_x + (avail - visible_width).max(0.0),
            TextAlign::Justify => {
                if soft_wrapped && visible_width < avail {
                    apply_justification(&mut fragments, &content.text, avail - visible_width);
                }
                start_x
            }
        };

        for frag in &mut fragments {
            let cur = frag.x();
            frag.set_x(cur + x_offset);
        }

        visual_lines.push(VisualLine {
            doc_range,
            rect: Rect::new(start_x, y, avail, lh),
            baseline_y,
            ascent: max_ascent,
            descent: max_descent,
            soft_wrapped,
            base_direction_rtl: bidi.base_rtl,
            fragments,
        });
        y += lh;
    }

    ParagraphLayout {
        width: max_width,
        height: y,
        lines: visual_lines,
        hidden_ranges: Vec::new(),
    }
}

// Shape and wrap only visible text, then map geometry and glyph indices back to source.
#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_source_paragraph<S: TextShaper>(
    block_id: BlockId,
    content: &InlineContent,
    ranges: &[Range<usize>],
    style: &BlockStyle,
    sheet: &StyleSheet,
    config: &DocumentLayoutConfig,
    max_width: f32,
    zoom: f32,
    shaper: &mut S,
) -> ParagraphLayout<S::Backend> {
    let text = &content.text;
    let mut seams: Vec<(usize, Range<usize>)> = Vec::new();
    let mut visible = InlineContent::empty();
    let mut cursor = 0;
    let mut spans = content.spans.iter().peekable();
    let mut objects = content.objects.iter().peekable();
    let mut append_visible = |visible: &mut InlineContent, start: usize, end: usize| {
        while objects
            .peek()
            .is_some_and(|entry| entry.byte_offset < start)
        {
            objects.next();
        }
        while let Some(span) = spans.peek().filter(|span| span.range.start < end) {
            let from = start.max(span.range.start);
            let to = end.min(span.range.end);
            if from < to {
                let visible_base = visible.len();
                visible.push_text(&text[from..to], span.style.clone());
                while let Some(entry) = objects.peek().filter(|entry| entry.byte_offset < to) {
                    if entry.byte_offset >= from {
                        visible
                            .objects
                            .push(crate::model::inline::InlineObjectEntry {
                                id: entry.id,
                                byte_offset: visible_base + (entry.byte_offset - from),
                                object: entry.object.clone(),
                            });
                    }
                    objects.next();
                }
            }
            if span.range.end > end {
                break;
            }
            spans.next();
        }
    };
    for range in ranges {
        if range.start < cursor || range.is_empty() || text.get(range.clone()).is_none() {
            continue;
        }
        append_visible(&mut visible, cursor, range.start);
        if let Some((_, previous)) = seams.last_mut()
            && previous.end == range.start
        {
            previous.end = range.end;
        } else {
            seams.push((visible.len(), range.clone()));
        }
        cursor = range.end;
    }
    append_visible(&mut visible, cursor, text.len());
    let mut layout = layout_paragraph_for_block(
        Some(block_id),
        &visible,
        style,
        sheet,
        config,
        max_width,
        zoom,
        shaper,
    );
    let remap = |offset: usize, after: bool| {
        let index = seams.partition_point(|(seam, _)| *seam < offset);
        if let Some((seam, range)) = seams.get(index)
            && *seam == offset
        {
            return if after { range.end } else { range.start };
        }
        index.checked_sub(1).map_or(offset, |previous| {
            let (seam, range) = &seams[previous];
            range.end + (offset - seam)
        })
    };
    for line in &mut layout.lines {
        let start = remap(line.doc_range.start, line.doc_range.start != 0);
        line.doc_range = start..remap(line.doc_range.end, true);
        for fragment in &mut line.fragments {
            match fragment {
                LineFragment::Text(text) => {
                    let mut points: Vec<(usize, f32)> = Vec::with_capacity(text.x_for_byte.len());
                    let mut seam_index =
                        seams.partition_point(|(offset, _)| *offset < text.doc_range.start);
                    for (offset, x) in text.x_for_byte.drain(..) {
                        while let Some((seam, range)) = seams.get(seam_index)
                            && *seam <= offset
                        {
                            let seam_x = if *seam == offset {
                                x
                            } else if let Some(&(previous, previous_x)) = points.last() {
                                let ratio = (range.start - previous) as f32
                                    / (remap(offset, false) - previous) as f32;
                                previous_x + (x - previous_x) * ratio
                            } else {
                                x
                            };
                            points.push((range.start, seam_x));
                            if *seam < offset {
                                points.push((range.end, seam_x));
                            }
                            seam_index += 1;
                        }
                        points.push((remap(offset, true), x));
                    }
                    text.x_for_byte = points;
                    text.doc_range =
                        remap(text.doc_range.start, false)..remap(text.doc_range.end, true);
                    for decoration in &mut text.decorations {
                        decoration.doc_range = remap(decoration.doc_range.start, true)
                            ..remap(decoration.doc_range.end, false);
                    }
                    for run in &mut text.runs {
                        for glyph in &mut run.glyphs {
                            glyph.byte_index = remap(glyph.byte_index, true);
                        }
                    }
                }
                LineFragment::Tab(tab) => {
                    tab.doc_range =
                        remap(tab.doc_range.start, true)..remap(tab.doc_range.end, false);
                }
                LineFragment::InlineBox(inline_box) => {
                    inline_box.doc_range = remap(inline_box.doc_range.start, true)
                        ..remap(inline_box.doc_range.end, false);
                }
            }
        }
    }
    layout.hidden_ranges = seams.into_iter().map(|(_, range)| range).collect();
    layout
}

fn resolve_line_height(spec: LineHeight, text_natural: f32, natural: f32, zoom: f32) -> f32 {
    match spec {
        LineHeight::Multiplier(m) => (text_natural * m).max(natural),
        LineHeight::ExactPt(pt) => pt_to_px(pt, zoom).max(1.0),
    }
}

fn next_tab_stop(
    abs_x: f32,
    tab_stops: &[crate::model::style::TabStop],
    default_interval_px: f32,
    zoom: f32,
) -> f32 {
    let mut best: Option<f32> = None;
    for stop in tab_stops {
        let px = pt_to_px(stop.position_pt, zoom);
        if px > abs_x + 0.5 {
            best = Some(match best {
                Some(cur) => cur.min(px),
                None => px,
            });
        }
    }
    if let Some(target) = best {
        target
    } else {
        let step = ((abs_x + 0.5) / default_interval_px).floor() + 1.0;
        step * default_interval_px
    }
}
