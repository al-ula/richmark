use super::*;

impl<B: GlyphBackend> ParagraphLayout<B> {
    pub fn hit_test(&self, local_point: Point) -> HitResult {
        let mut hit = self.hit_test_geometry(local_point);
        if let Some(range) = self
            .hidden_ranges
            .iter()
            .find(|range| range.start <= hit.offset && hit.offset <= range.end)
        {
            let line = &self.lines[self.line_index_for_pos(hit.offset, hit.affinity)];
            if !line.fragments.is_empty()
                && range.start > line.doc_range.start
                && self
                    .lines
                    .last()
                    .is_some_and(|last| range.end == last.doc_range.end)
            {
                hit.offset = range.start;
            } else {
                hit.offset = range.end;
            }
        }
        hit
    }

    pub(super) fn hit_test_geometry(&self, local_point: Point) -> HitResult {
        if self.lines.is_empty() {
            return HitResult {
                offset: 0,
                affinity: Affinity::Downstream,
                inline_object: None,
                link: None,
            };
        }

        // Binary-search visual lines by vertical span.
        let line_idx = match self.lines.binary_search_by(|line| {
            if local_point.y < line.rect.y {
                std::cmp::Ordering::Greater
            } else if local_point.y > line.rect.bottom() {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        }) {
            Ok(idx) => idx,
            Err(0) => 0,
            Err(idx) => (idx - 1).min(self.lines.len() - 1),
        };

        let line = &self.lines[line_idx];
        if line.fragments.is_empty() {
            return HitResult {
                offset: line.doc_range.start,
                affinity: Affinity::Downstream,
                inline_object: None,
                link: None,
            };
        }

        let Some(first) = line.fragments.first() else {
            return HitResult {
                offset: line.doc_range.start,
                affinity: Affinity::Downstream,
                inline_object: None,
                link: None,
            };
        };
        if local_point.x <= first.x() {
            let offset = if line.base_direction_rtl {
                line.doc_range.end
            } else {
                line.doc_range.start
            };
            return HitResult {
                offset,
                affinity: if line.soft_wrapped && offset == line.doc_range.end {
                    Affinity::Upstream
                } else {
                    Affinity::Downstream
                },
                inline_object: None,
                link: None,
            };
        }

        for frag in &line.fragments {
            let right = frag.x() + frag.width();
            if local_point.x <= right {
                return match frag {
                    LineFragment::Text(t) => {
                        let local_x = local_point.x - t.x;
                        let offset = t.byte_for_local_x(local_x);
                        let affinity = if line.soft_wrapped && offset == line.doc_range.end {
                            Affinity::Upstream
                        } else {
                            Affinity::Downstream
                        };
                        let link = t
                            .byte_containing_local_x(local_x)
                            .and_then(|byte| t.link_at(byte))
                            .cloned();
                        HitResult {
                            offset,
                            affinity,
                            inline_object: None,
                            link,
                        }
                    }
                    LineFragment::InlineBox(b) => {
                        let mid = b.x + b.width * 0.5;
                        let offset = if local_point.x < mid {
                            b.doc_range.start
                        } else {
                            b.doc_range.end
                        };
                        HitResult {
                            offset,
                            affinity: Affinity::Downstream,
                            inline_object: Some(b.object_id),
                            link: b.link.clone(),
                        }
                    }
                    LineFragment::Tab(t) => {
                        let mid = t.x + t.width * 0.5;
                        let offset = if local_point.x < mid {
                            t.doc_range.start
                        } else {
                            t.doc_range.end
                        };
                        HitResult {
                            offset,
                            affinity: Affinity::Downstream,
                            inline_object: None,
                            link: None,
                        }
                    }
                };
            }
        }

        let end_offset = if line.base_direction_rtl {
            line.doc_range.start
        } else {
            line.doc_range.end
        };
        HitResult {
            offset: end_offset,
            affinity: if line.soft_wrapped && end_offset == line.doc_range.end {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            },
            inline_object: None,
            link: None,
        }
    }

    pub fn line_index_for_pos(&self, offset: usize, affinity: Affinity) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        for (idx, line) in self.lines.iter().enumerate() {
            let is_last = idx + 1 == self.lines.len();
            if offset < line.doc_range.start {
                return idx;
            }
            if offset < line.doc_range.end {
                return idx;
            }
            if offset == line.doc_range.end
                && (is_last || !line.soft_wrapped || affinity == Affinity::Upstream)
            {
                return idx;
            }
        }
        self.lines.len() - 1
    }

    pub fn caret_rect(&self, offset: usize, affinity: Affinity) -> Rect {
        if self.lines.is_empty() {
            return Rect::new(0.0, 0.0, 2.0, 16.0);
        }
        let line_idx = self.line_index_for_pos(offset, affinity);
        let line = &self.lines[line_idx];
        let x = line.x_for_offset(offset);
        let (top, height) = line.caret_vertical_metrics(offset);
        Rect::new(x, top, 2.0, height)
    }

    pub fn selection_rects(
        &self,
        range: Range<usize>,
        include_trailing_newline: bool,
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        if range.is_empty() && !include_trailing_newline {
            return rects;
        }
        for (idx, line) in self.lines.iter().enumerate() {
            let is_last = idx + 1 == self.lines.len();
            if range.end < line.doc_range.start {
                break;
            }
            if range.start > line.doc_range.end {
                continue;
            }
            if range.start == line.doc_range.end && (!is_last || !include_trailing_newline) {
                continue;
            }
            let s = range.start.max(line.doc_range.start);
            let e = range.end.min(line.doc_range.end);

            if line.fragments.is_empty() {
                if is_last && include_trailing_newline {
                    let x0 = line.x_for_offset(s);
                    rects.push(Rect::new(x0, line.rect.y, 6.0, line.rect.height));
                }
                continue;
            }

            // Compute per-fragment visual spans so mixed LTR/RTL selections produce exact
            // disjoint rectangles when a logical range crosses BiDi boundaries.
            let mut spans: Vec<(f32, f32)> = Vec::new();
            for frag in &line.fragments {
                let frag_range = frag.doc_range();
                let fs = s.max(frag_range.start);
                let fe = e.min(frag_range.end);
                if fs >= fe {
                    continue;
                }
                let (x_a, x_b) = match frag {
                    LineFragment::Text(t) => {
                        (t.x + t.local_x_for_byte(fs), t.x + t.local_x_for_byte(fe))
                    }
                    LineFragment::InlineBox(b) => (b.x, b.x + b.width),
                    LineFragment::Tab(t) => (t.x, t.x + t.width),
                };
                let left = x_a.min(x_b);
                let right = x_a.max(x_b);
                if right > left {
                    spans.push((left, right));
                }
            }

            if is_last && include_trailing_newline {
                let end_x = line
                    .fragments
                    .last()
                    .map(|last| last.x() + last.width())
                    .unwrap_or(line.rect.x);
                spans.push((end_x, end_x + 6.0));
            }

            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut merged: Vec<(f32, f32)> = Vec::with_capacity(spans.len());
            for (left, right) in spans {
                if let Some(last) = merged.last_mut()
                    && left <= last.1 + 0.5
                {
                    last.1 = last.1.max(right);
                } else {
                    merged.push((left, right));
                }
            }
            for (left, right) in merged {
                if right > left {
                    rects.push(Rect::new(left, line.rect.y, right - left, line.rect.height));
                }
            }
        }
        rects
    }

    pub fn vertical_step(
        &self,
        offset: usize,
        affinity: Affinity,
        goal_x: f32,
        delta_lines: isize,
    ) -> Option<(usize, Affinity)> {
        if self.lines.is_empty() {
            return None;
        }
        let cur = self.line_index_for_pos(offset, affinity) as isize;
        let target = cur + delta_lines;
        if target < 0 || target >= self.lines.len() as isize {
            return None;
        }
        let line = &self.lines[target as usize];
        let hit = self.hit_test(Point::new(goal_x, line.rect.center().y));
        Some((hit.offset, hit.affinity))
    }
}
