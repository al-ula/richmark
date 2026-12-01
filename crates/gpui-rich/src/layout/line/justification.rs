use super::*;

pub(super) fn compute_visible_line_width<B: GlyphBackend>(
    fragments: &[LineFragment<B>],
    full_text: &str,
    soft_wrapped: bool,
) -> f32 {
    let Some(last) = fragments.last() else {
        return 0.0;
    };
    let mut right = last.x() + last.width();
    if !soft_wrapped {
        return right;
    }
    for frag in fragments.iter().rev() {
        match frag {
            LineFragment::Text(t) => {
                let slice = &full_text[t.doc_range.clone()];
                let trimmed = slice.trim_end_matches(' ');
                if trimmed.len() == slice.len() {
                    return t.x + t.width;
                }
                if !trimmed.is_empty() {
                    let trim_byte = t.doc_range.start + trimmed.len();
                    return t.x + t.local_x_for_byte(trim_byte);
                }
                right = t.x;
            }
            LineFragment::InlineBox(_) | LineFragment::Tab(_) => {
                return frag.x() + frag.width();
            }
        }
    }
    right
}

pub(super) fn apply_justification<B: GlyphBackend>(
    fragments: &mut [LineFragment<B>],
    full_text: &str,
    extra_width: f32,
) {
    if fragments.is_empty() || extra_width <= 0.1 {
        return;
    }
    let line_end = fragments
        .iter()
        .map(|frag| frag.doc_range().end)
        .max()
        .unwrap_or(0);
    let trimmed_end = full_text
        .get(..line_end)
        .map(|slice| slice.trim_end_matches(' ').len())
        .unwrap_or(line_end);

    let mut space_positions = Vec::new();
    for frag in fragments.iter() {
        if let LineFragment::Text(t) = frag {
            for (rel, ch) in full_text[t.doc_range.clone()].char_indices() {
                let abs = t.doc_range.start + rel;
                if ch == ' ' && abs < trimmed_end {
                    space_positions.push(abs);
                }
            }
        }
    }

    if space_positions.is_empty() {
        return;
    }
    let per_space = extra_width / (space_positions.len() as f32);

    let mut cumulative_shift = 0.0f32;

    for frag in fragments.iter_mut() {
        match frag {
            LineFragment::Text(t) => {
                t.x += cumulative_shift;
                let local_spaces: Vec<usize> = space_positions
                    .iter()
                    .copied()
                    .filter(|&sp| sp >= t.doc_range.start && sp < t.doc_range.end)
                    .collect();
                if local_spaces.is_empty() {
                    continue;
                }
                let is_rtl = t.is_rtl();
                let shift_for_byte = |b: usize| -> f32 {
                    let count = if is_rtl {
                        local_spaces.iter().filter(|&&sp| sp >= b).count()
                    } else {
                        local_spaces.iter().filter(|&&sp| sp < b).count()
                    };
                    count as f32 * per_space
                };
                for run in &mut t.runs {
                    for g in &mut run.glyphs {
                        g.x += shift_for_byte(g.byte_index);
                    }
                }
                for (b, lx) in &mut t.x_for_byte {
                    *lx += shift_for_byte(*b);
                }
                let added = local_spaces.len() as f32 * per_space;
                t.width += added;
                cumulative_shift += added;
            }
            LineFragment::InlineBox(b) => {
                b.x += cumulative_shift;
            }
            LineFragment::Tab(t) => {
                t.x += cumulative_shift;
            }
        }
    }
}
