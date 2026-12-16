use super::*;

pub(super) fn itemize_and_shape<S: TextShaper>(
    block_id: Option<BlockId>,
    content: &InlineContent,
    base_text: &ResolvedTextStyle,
    bidi: &ParagraphBidi,
    available_width: f32,
    zoom: f32,
    shaper: &mut S,
) -> Vec<ShapedItem<S::Backend>> {
    let standalone_object = content.objects.len() == 1
        && content
            .text
            .chars()
            .all(|ch| ch == OBJECT_REPLACEMENT_CHAR || ch.is_whitespace());
    let mut items = Vec::new();
    let mut pending_text: Vec<PendingRun> = Vec::new();

    let flush_pending =
        |pending: &mut Vec<PendingRun>, out: &mut Vec<ShapedItem<S::Backend>>, shaper: &mut S| {
            let (Some(first_run), Some(last_run)) = (pending.first(), pending.last()) else {
                return;
            };
            let segment_start = first_run.doc_range.start;
            let segment_end = last_run.doc_range.end;
            let first = &first_run.resolved;
            let bidi_level = first_run.bidi_level;
            let font_size_px = pt_to_px(first.font_size_pt, zoom).max(1.0);
            let baseline_shift_px = pt_to_px(first.baseline_shift_pt, zoom);

            let run_specs: Vec<ShaperRunSpec> = pending
                .iter()
                .map(|run| {
                    ShaperRunSpec::from_resolved(run.doc_range.len(), &run.resolved)
                        .with_bidi_level(run.bidi_level)
                })
                .collect();
            let decorations: Vec<DecorationSpan> = pending
                .iter()
                .filter(|run| {
                    run.resolved.background.is_some()
                        || run.resolved.underline.is_some()
                        || run.resolved.strikethrough
                        || run.resolved.inline_code
                        || run.resolved.link.is_some()
                })
                .map(|run| DecorationSpan {
                    doc_range: run.doc_range.clone(),
                    background: run.resolved.background,
                    underline: run.resolved.underline,
                    strikethrough: run.resolved.strikethrough,
                    inline_code: run.resolved.inline_code,
                    link: run.resolved.link.clone(),
                })
                .collect();

            let text_slice = content.text.get(segment_start..segment_end).unwrap_or("");
            let segment = shaper.shape_segment(text_slice, font_size_px, &run_specs);
            let glyph_orders = segment
                .runs
                .iter()
                .map(|run| GlyphOrder::of(&run.glyphs))
                .collect();
            out.push(ShapedItem::Text {
                doc_range: segment_start..segment_end,
                font_size_px,
                baseline_shift_px,
                bidi_level,
                segment,
                glyph_orders,
                decorations,
            });
            pending.clear();
        };

    for span in &content.spans {
        let resolved = span.style.resolve(base_text);
        let mut cursor = span.range.start;
        let mut cursor_level = bidi.level_at(cursor);

        for (rel_idx, ch) in content.text[span.range.clone()].char_indices() {
            let abs_idx = span.range.start + rel_idx;
            let ch_len = ch.len_utf8();
            let object = if ch == OBJECT_REPLACEMENT_CHAR {
                content.object_at(abs_idx)
            } else {
                None
            };
            if object.is_some() || ch == '\t' || ch == '\n' {
                if abs_idx > cursor {
                    push_text_run(
                        &mut pending_text,
                        cursor..abs_idx,
                        &resolved,
                        cursor_level,
                        zoom,
                        &mut items,
                        &flush_pending,
                        shaper,
                    );
                }
                flush_pending(&mut pending_text, &mut items, shaper);
                if ch == '\t' {
                    items.push(ShapedItem::Tab {
                        doc_range: abs_idx..(abs_idx + ch_len),
                    });
                } else if ch == '\n' {
                    items.push(ShapedItem::HardBreak {
                        doc_range: abs_idx..(abs_idx + ch_len),
                    });
                } else if let Some(entry) = object {
                    let object = shaper
                        .resolve_inline_object(&entry.object)
                        .unwrap_or_else(|| entry.object.clone());
                    let raw_metrics = if standalone_object
                        && let InlineObject::Image { asset_id, .. } = &object
                        && shaper.is_image_unavailable(asset_id)
                    {
                        let height =
                            (pt_to_px(resolved.font_size_pt, zoom) * 3.6).max(pt_to_px(48.0, zoom));
                        InlineBoxMetrics::new(available_width, height, InlineVAlign::Baseline)
                    } else {
                        let mut measured = shaper.measure_inline_object_with_style(
                            block_id, entry.id, &object, &resolved, zoom,
                        );
                        if matches!(object, InlineObject::Image { .. })
                            && measured.is_valid()
                            && available_width > 0.0
                            && measured.width > available_width
                        {
                            let scale = available_width / measured.width;
                            measured.width = available_width;
                            measured.height = (measured.height * scale).max(1.0);
                            if measured.depth > 0.0 {
                                measured.depth *= scale;
                            }
                        }
                        measured
                    };
                    let metrics = if raw_metrics.is_valid() {
                        raw_metrics
                    } else {
                        InlineBoxMetrics::new(
                            pt_to_px(72.0, zoom),
                            pt_to_px(18.0, zoom),
                            InlineVAlign::Middle,
                        )
                    };
                    items.push(ShapedItem::InlineBox {
                        doc_range: abs_idx..(abs_idx + ch_len),
                        object_id: entry.id,
                        object,
                        metrics,
                        font_size_pt: resolved.font_size_pt,
                        text_color: resolved.color,
                        link: resolved.link.clone(),
                    });
                }
                cursor = abs_idx + ch_len;
                cursor_level = bidi.level_at(cursor);
            } else {
                let char_level = bidi.level_at(abs_idx);
                if abs_idx > cursor && char_level != cursor_level {
                    push_text_run(
                        &mut pending_text,
                        cursor..abs_idx,
                        &resolved,
                        cursor_level,
                        zoom,
                        &mut items,
                        &flush_pending,
                        shaper,
                    );
                    cursor = abs_idx;
                    cursor_level = char_level;
                } else if abs_idx == cursor {
                    cursor_level = char_level;
                }
            }
        }

        if cursor < span.range.end {
            push_text_run(
                &mut pending_text,
                cursor..span.range.end,
                &resolved,
                cursor_level,
                zoom,
                &mut items,
                &flush_pending,
                shaper,
            );
        }
    }

    flush_pending(&mut pending_text, &mut items, shaper);
    items
}

#[allow(clippy::too_many_arguments)]
fn push_text_run<S: TextShaper, FFlush>(
    pending: &mut Vec<PendingRun>,
    doc_range: Range<usize>,
    resolved: &ResolvedTextStyle,
    bidi_level: u8,
    zoom: f32,
    items: &mut Vec<ShapedItem<S::Backend>>,
    flush: &FFlush,
    shaper: &mut S,
) where
    FFlush: Fn(&mut Vec<PendingRun>, &mut Vec<ShapedItem<S::Backend>>, &mut S),
{
    if let Some(prev) = pending.last() {
        let same_size = quantize_tenth(pt_to_px(prev.resolved.font_size_pt, zoom))
            == quantize_tenth(pt_to_px(resolved.font_size_pt, zoom));
        let same_shift = quantize_tenth(pt_to_px(prev.resolved.baseline_shift_pt, zoom))
            == quantize_tenth(pt_to_px(resolved.baseline_shift_pt, zoom));
        let same_bidi = prev.bidi_level == bidi_level;
        let contiguous = prev.doc_range.end == doc_range.start;
        if !(same_size && same_shift && same_bidi && contiguous) {
            flush(pending, items, shaper);
        }
    }
    pending.push(PendingRun {
        doc_range,
        resolved: resolved.clone(),
        bidi_level,
    });
}

pub(super) fn measure_items_range_width<B: GlyphBackend>(
    items: &[ShapedItem<B>],
    range: Range<usize>,
) -> f32 {
    if range.is_empty() {
        return 0.0;
    }
    let first = items.partition_point(|item| item.doc_range().end <= range.start);
    let last = first + items[first..].partition_point(|item| item.doc_range().start < range.end);
    let mut total_width = 0.0f32;
    for item in &items[first..last] {
        let ir = item.doc_range();
        let s = ir.start.max(range.start);
        let e = ir.end.min(range.end);
        if s >= e {
            continue;
        }
        match item {
            ShapedItem::Text {
                doc_range, segment, ..
            } => {
                let x_s = segment.x_at_byte(s - doc_range.start);
                let x_e = segment.x_at_byte(e - doc_range.start);
                total_width += (x_e - x_s).abs();
            }
            ShapedItem::InlineBox { metrics, .. } => {
                total_width += metrics.width;
            }
            ShapedItem::Tab { .. } | ShapedItem::HardBreak { .. } => {}
        }
    }
    total_width
}

pub(super) fn slice_items_range<B: GlyphBackend>(
    items: &[ShapedItem<B>],
    range: Range<usize>,
) -> Vec<LineFragment<B>> {
    let first = items.partition_point(|item| item.doc_range().end <= range.start);
    let last = first + items[first..].partition_point(|item| item.doc_range().start < range.end);
    let mut out = Vec::new();
    for item in &items[first..last] {
        let ir = item.doc_range();
        let s = ir.start.max(range.start);
        let e = ir.end.min(range.end);
        if s >= e {
            continue;
        }
        match item {
            ShapedItem::Text {
                doc_range,
                font_size_px,
                baseline_shift_px,
                bidi_level,
                segment,
                glyph_orders,
                decorations,
            } => {
                let local_s = s - doc_range.start;
                let local_e = e - doc_range.start;
                let x_s = segment.x_at_byte(local_s);
                let x_e = segment.x_at_byte(local_e);
                let left_x = x_s.min(x_e);
                let right_x = x_s.max(x_e);
                let width = (right_x - left_x).max(0.0);

                let mut runs = Vec::new();
                for (run, &order) in segment.runs.iter().zip(glyph_orders) {
                    let local_range = local_s..local_e;
                    let candidates = order.candidates(&run.glyphs, local_range.clone());
                    let project = |glyph: &ShapedGlyph<B::Glyph>| ShapedGlyph {
                        glyph_id: glyph.glyph_id,
                        x: glyph.x - left_x,
                        y: glyph.y,
                        byte_index: doc_range.start + glyph.byte_index,
                        is_emoji: glyph.is_emoji,
                    };
                    let glyphs: Vec<_> = match order {
                        GlyphOrder::Unordered => candidates
                            .iter()
                            .filter(|glyph| local_range.contains(&glyph.byte_index))
                            .map(project)
                            .collect(),
                        _ => candidates.iter().map(project).collect(),
                    };
                    if !glyphs.is_empty() {
                        runs.push(ShapedGlyphRun {
                            font: run.font,
                            color: run.color,
                            glyphs,
                        });
                    }
                }

                let positions = &segment.x_for_byte;
                let start = positions.partition_point(|&(byte, _)| byte <= local_s);
                let end = positions.partition_point(|&(byte, _)| byte < local_e);
                let mut x_for_byte = Vec::with_capacity(end - start + 2);
                x_for_byte.push((s, (x_s - left_x).clamp(0.0, width)));
                for &(lb, lx) in &positions[start..end] {
                    x_for_byte.push((doc_range.start + lb, (lx - left_x).clamp(0.0, width)));
                }
                x_for_byte.push((e, (x_e - left_x).clamp(0.0, width)));

                let first = decorations.partition_point(|span| span.doc_range.end <= s);
                let last =
                    first + decorations[first..].partition_point(|span| span.doc_range.start < e);

                let sliced_decs = decorations[first..last]
                    .iter()
                    .filter_map(|d| {
                        let ds = d.doc_range.start.max(s);
                        let de = d.doc_range.end.min(e);
                        if ds < de {
                            Some(DecorationSpan {
                                doc_range: ds..de,
                                background: d.background,
                                underline: d.underline,
                                strikethrough: d.strikethrough,
                                inline_code: d.inline_code,
                                link: d.link.clone(),
                            })
                        } else {
                            None
                        }
                    })
                    .collect();

                out.push(LineFragment::Text(TextFragment {
                    doc_range: s..e,
                    x: 0.0,
                    width,
                    font_size_px: *font_size_px,
                    ascent: segment.ascent,
                    descent: segment.descent,
                    baseline_shift_px: *baseline_shift_px,
                    bidi_level: *bidi_level,
                    x_for_byte,
                    runs,
                    decorations: sliced_decs,
                }));
            }
            ShapedItem::InlineBox {
                doc_range,
                object_id,
                object,
                metrics,
                font_size_pt,
                text_color,
                link,
            } => {
                out.push(LineFragment::InlineBox(InlineBoxFragment {
                    doc_range: doc_range.clone(),
                    object_id: *object_id,
                    object: object.clone(),
                    x: 0.0,
                    width: metrics.width,
                    height: metrics.height,
                    depth: metrics.depth,
                    valign: metrics.valign,
                    font_size_pt: *font_size_pt,
                    text_color: *text_color,
                    link: link.clone(),
                }));
            }
            ShapedItem::Tab { doc_range } => {
                out.push(LineFragment::Tab(TabFragment {
                    doc_range: doc_range.clone(),
                    x: 0.0,
                    width: 0.0,
                }));
            }
            ShapedItem::HardBreak { .. } => {}
        }
    }
    out
}

pub(super) fn append_positioned_fragments<B: GlyphBackend>(
    line_frags: &mut Vec<LineFragment<B>>,
    cur_x: &mut f32,
    new_frags: Vec<LineFragment<B>>,
) {
    for mut frag in new_frags {
        let w = frag.width();
        let can_merge = matches!(
            (line_frags.last(), &frag),
            (Some(LineFragment::Text(prev)), LineFragment::Text(next))
                if prev.doc_range.end == next.doc_range.start
                    && quantize_tenth(prev.font_size_px) == quantize_tenth(next.font_size_px)
                    && quantize_tenth(prev.baseline_shift_px) == quantize_tenth(next.baseline_shift_px)
                    && prev.bidi_level == next.bidi_level
        );

        if can_merge
            && let Some(LineFragment::Text(prev)) = line_frags.last_mut()
            && let LineFragment::Text(next) = frag
        {
            if prev.is_rtl() {
                // Inside an RTL fragment, higher logical offsets sit visually to the left.
                let dx = next.width;
                for run in &mut prev.runs {
                    for g in &mut run.glyphs {
                        g.x += dx;
                    }
                }
                for (_, lx) in &mut prev.x_for_byte {
                    *lx += dx;
                }
                let mut combined_runs = next.runs;
                for run in prev.runs.drain(..) {
                    if let Some(last_run) = combined_runs.last_mut()
                        && last_run.font == run.font
                        && last_run.color == run.color
                    {
                        last_run.glyphs.extend(run.glyphs);
                    } else {
                        combined_runs.push(run);
                    }
                }
                prev.runs = combined_runs;
                for &(b, lx) in next.x_for_byte.iter().skip(1) {
                    prev.x_for_byte.push((b, lx));
                }
            } else {
                let dx = prev.width;
                for mut run in next.runs {
                    for g in &mut run.glyphs {
                        g.x += dx;
                    }
                    if let Some(last_run) = prev.runs.last_mut()
                        && last_run.font == run.font
                        && last_run.color == run.color
                    {
                        last_run.glyphs.extend(run.glyphs);
                    } else {
                        prev.runs.push(run);
                    }
                }
                for &(b, lx) in next.x_for_byte.iter().skip(1) {
                    prev.x_for_byte.push((b, lx + dx));
                }
            }
            for dec in next.decorations {
                if let Some(last_dec) = prev.decorations.last_mut()
                    && last_dec.doc_range.end == dec.doc_range.start
                    && last_dec.background == dec.background
                    && last_dec.underline == dec.underline
                    && last_dec.strikethrough == dec.strikethrough
                    && last_dec.inline_code == dec.inline_code
                    && last_dec.link == dec.link
                {
                    last_dec.doc_range.end = dec.doc_range.end;
                } else {
                    prev.decorations.push(dec);
                }
            }
            prev.doc_range.end = next.doc_range.end;
            prev.width += w;
            *cur_x += w;
        } else {
            frag.set_x(*cur_x);
            *cur_x += w;
            line_frags.push(frag);
        }
    }
}

/// Applies UAX #9 Rule L1 (trailing whitespace reset) and Rule L2 (level-based reversal)
/// to convert logical line fragments into visual left-to-right order.
pub(super) fn reorder_visual_line_fragments<B: GlyphBackend>(
    fragments: &mut [LineFragment<B>],
    full_text: &str,
    bidi: &ParagraphBidi,
) {
    let base_level = bidi.base_level();
    let mut levels: Vec<u8> = fragments
        .iter()
        .map(|frag| match frag {
            LineFragment::Text(t) => t.bidi_level,
            LineFragment::InlineBox(b) => bidi.level_at(b.doc_range.start),
            LineFragment::Tab(_) => base_level,
        })
        .collect();

    // UAX #9 L1: reset trailing whitespace-only fragments to the paragraph base level.
    for (frag, level) in fragments.iter().zip(levels.iter_mut()).rev() {
        let is_whitespace_only = match frag {
            LineFragment::Text(t) => full_text
                .get(t.doc_range.clone())
                .is_some_and(|slice| slice.chars().all(char::is_whitespace)),
            LineFragment::Tab(_) => true,
            LineFragment::InlineBox(_) => false,
        };
        if is_whitespace_only {
            *level = base_level;
        } else {
            break;
        }
    }

    let max_level = levels.iter().copied().max().unwrap_or(0);
    let min_odd_level = levels
        .iter()
        .copied()
        .filter(|&level| level % 2 == 1)
        .min()
        .unwrap_or(max_level.saturating_add(1));

    if max_level >= min_odd_level {
        for target_level in (min_odd_level..=max_level).rev() {
            let mut idx = 0usize;
            while idx < fragments.len() {
                if levels[idx] >= target_level {
                    let start = idx;
                    while idx < fragments.len() && levels[idx] >= target_level {
                        idx += 1;
                    }
                    fragments[start..idx].reverse();
                    levels[start..idx].reverse();
                } else {
                    idx += 1;
                }
            }
        }
    }

    let mut visual_x = 0.0f32;
    for frag in fragments.iter_mut() {
        frag.set_x(visual_x);
        visual_x += frag.width();
    }
}
