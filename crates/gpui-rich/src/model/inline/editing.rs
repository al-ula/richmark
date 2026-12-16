use super::*;

impl InlineContent {
    /// Inserts UTF-8 text at `offset` with `style` (or inheriting local style if `None`).
    pub fn insert_text(&mut self, offset: usize, text: &str, style: Option<InlineStyle>) {
        if text.is_empty() {
            return;
        }
        assert!(self.text.is_char_boundary(offset));
        let delta = text.len();
        let added_ascii = text.is_ascii();
        let added_utf16 = if added_ascii {
            delta
        } else {
            text.encode_utf16().count()
        };

        // Fast path: inheriting style extends the covering span in place with zero Vec allocations.
        if style.is_none() && !self.spans.is_empty() {
            self.text.insert_str(offset, text);
            self.is_ascii &= added_ascii;
            self.utf16_len += added_utf16;
            for obj in &mut self.objects {
                if obj.byte_offset >= offset {
                    obj.byte_offset += delta;
                }
            }
            let target_idx = if offset > 0 {
                let query = offset - 1;
                let idx = self.spans.partition_point(|span| span.range.end <= query);
                idx.min(self.spans.len() - 1)
            } else {
                0
            };
            if let Some(target) = self.spans.get_mut(target_idx) {
                target.range.end += delta;
            }
            for span in &mut self.spans[(target_idx + 1)..] {
                span.range.start += delta;
                span.range.end += delta;
            }
            return;
        }

        let applied_style = style.unwrap_or_else(|| {
            if offset > 0 {
                self.style_at(offset - 1)
            } else {
                self.style_at(0)
            }
        });

        self.text.insert_str(offset, text);
        self.is_ascii &= added_ascii;
        self.utf16_len += added_utf16;

        for obj in &mut self.objects {
            if obj.byte_offset >= offset {
                obj.byte_offset += delta;
            }
        }

        let mut new_spans = Vec::with_capacity(self.spans.len() + 2);
        let mut inserted = false;
        for span in self.spans.drain(..) {
            if span.range.end <= offset {
                new_spans.push(span);
            } else if span.range.start >= offset {
                if !inserted {
                    new_spans.push(StyleSpan {
                        range: offset..(offset + delta),
                        style: applied_style.clone(),
                    });
                    inserted = true;
                }
                new_spans.push(StyleSpan {
                    range: (span.range.start + delta)..(span.range.end + delta),
                    style: span.style,
                });
            } else {
                new_spans.push(StyleSpan {
                    range: span.range.start..offset,
                    style: span.style.clone(),
                });
                new_spans.push(StyleSpan {
                    range: offset..(offset + delta),
                    style: applied_style.clone(),
                });
                new_spans.push(StyleSpan {
                    range: (offset + delta)..(span.range.end + delta),
                    style: span.style,
                });
                inserted = true;
            }
        }
        if !inserted {
            new_spans.push(StyleSpan {
                range: offset..(offset + delta),
                style: applied_style,
            });
        }
        self.spans = new_spans;
        self.merge_adjacent_spans();
    }

    /// Deletes `range` and returns the removed `InlineContent` slice (for Undo/Redo).
    pub fn delete_range(&mut self, range: Range<usize>) -> InlineContent {
        let removed = self.slice(range.clone());
        if range.is_empty() {
            return removed;
        }
        assert!(self.text.is_char_boundary(range.start));
        assert!(self.text.is_char_boundary(range.end));

        let delta = range.end - range.start;
        self.text.replace_range(range.clone(), "");
        self.utf16_len = self.utf16_len.saturating_sub(removed.utf16_len);
        if !self.is_ascii && !removed.is_ascii {
            self.is_ascii = self.text.is_ascii();
        }

        self.objects
            .retain(|obj| obj.byte_offset < range.start || obj.byte_offset >= range.end);
        for obj in &mut self.objects {
            if obj.byte_offset >= range.end {
                obj.byte_offset -= delta;
            }
        }

        // Update and coalesce spans in place without allocating a new Vec.
        let mut write = 0usize;
        let len = self.spans.len();
        for read in 0..len {
            let mut span = std::mem::replace(
                &mut self.spans[read],
                StyleSpan {
                    range: 0..0,
                    style: InlineStyle::default(),
                },
            );
            if span.range.end <= range.start {
                // Unchanged prefix span.
            } else if span.range.start >= range.end {
                span.range.start -= delta;
                span.range.end -= delta;
            } else {
                let new_start = span.range.start.min(range.start);
                let new_end = if span.range.end > range.end {
                    span.range.end - delta
                } else {
                    range.start
                };
                span.range = new_start..new_end;
            }
            if span.range.is_empty() {
                continue;
            }
            if write > 0
                && self.spans[write - 1].range.end == span.range.start
                && self.spans[write - 1].style == span.style
            {
                self.spans[write - 1].range.end = span.range.end;
            } else {
                self.spans[write] = span;
                write += 1;
            }
        }
        self.spans.truncate(write);
        removed
    }

    /// Inserts a previously captured `InlineContent` slice at `offset`.
    /// Inserts captured content as a copy, assigning destination-local object IDs.
    pub fn insert_content(&mut self, offset: usize, slice: &InlineContent) {
        self.insert_content_with_identity(offset, slice, false);
    }

    /// Restores removed content with its original object IDs (for undo).
    pub fn insert_content_preserving_object_ids(&mut self, offset: usize, slice: &InlineContent) {
        self.insert_content_with_identity(offset, slice, true);
    }

    pub(super) fn insert_content_with_identity(
        &mut self,
        offset: usize,
        slice: &InlineContent,
        preserve_object_ids: bool,
    ) {
        if slice.is_empty() {
            return;
        }
        assert!(self.text.is_char_boundary(offset));
        let delta = slice.text.len();
        self.text.insert_str(offset, &slice.text);

        for obj in &mut self.objects {
            if obj.byte_offset >= offset {
                obj.byte_offset += delta;
            }
        }
        for obj in &slice.objects {
            let id = if preserve_object_ids {
                self.next_object_id = self.next_object_id.max(obj.id.0.saturating_add(1));
                obj.id
            } else {
                let id = InlineObjectId(self.next_object_id);
                self.next_object_id = self.next_object_id.saturating_add(1);
                id
            };
            self.objects.push(InlineObjectEntry {
                id,
                byte_offset: offset + obj.byte_offset,
                object: obj.object.clone(),
            });
        }
        self.objects.sort_by_key(|e| e.byte_offset);

        let mut new_spans = Vec::with_capacity(self.spans.len() + slice.spans.len() + 1);
        let mut inserted = false;
        let push_slice = |out: &mut Vec<StyleSpan>| {
            for s in &slice.spans {
                out.push(StyleSpan {
                    range: (offset + s.range.start)..(offset + s.range.end),
                    style: s.style.clone(),
                });
            }
        };

        for span in self.spans.drain(..) {
            if span.range.end <= offset {
                new_spans.push(span);
            } else if span.range.start >= offset {
                if !inserted {
                    push_slice(&mut new_spans);
                    inserted = true;
                }
                new_spans.push(StyleSpan {
                    range: (span.range.start + delta)..(span.range.end + delta),
                    style: span.style,
                });
            } else {
                new_spans.push(StyleSpan {
                    range: span.range.start..offset,
                    style: span.style.clone(),
                });
                push_slice(&mut new_spans);
                new_spans.push(StyleSpan {
                    range: (offset + delta)..(span.range.end + delta),
                    style: span.style,
                });
                inserted = true;
            }
        }
        if !inserted {
            push_slice(&mut new_spans);
        }
        self.spans = new_spans;
        self.normalize();
    }

    /// Merges `overlay` style onto `range`, returning the previous spans inside `range` for Undo.
    pub fn apply_style(&mut self, range: Range<usize>, overlay: &InlineStyle) -> Vec<StyleSpan> {
        if range.is_empty() {
            return Vec::new();
        }
        assert!(self.text.is_char_boundary(range.start));
        assert!(self.text.is_char_boundary(range.end));

        let mut previous = Vec::new();
        let mut new_spans = Vec::with_capacity(self.spans.len() + 2);

        for span in self.spans.drain(..) {
            if span.range.end <= range.start || span.range.start >= range.end {
                new_spans.push(span);
                continue;
            }
            if span.range.start < range.start {
                new_spans.push(StyleSpan {
                    range: span.range.start..range.start,
                    style: span.style.clone(),
                });
            }
            let mid_start = span.range.start.max(range.start);
            let mid_end = span.range.end.min(range.end);
            previous.push(StyleSpan {
                range: mid_start..mid_end,
                style: span.style.clone(),
            });
            new_spans.push(StyleSpan {
                range: mid_start..mid_end,
                style: span.style.merge(overlay),
            });
            if span.range.end > range.end {
                new_spans.push(StyleSpan {
                    range: range.end..span.range.end,
                    style: span.style,
                });
            }
        }

        self.spans = new_spans;
        self.normalize();
        previous
    }

    /// Replaces the exact styles covering `spans` (used when undoing `apply_style`).
    pub fn restore_spans(&mut self, restored: &[StyleSpan]) {
        let (Some(first), Some(last)) = (restored.first(), restored.last()) else {
            return;
        };
        let range = first.range.start..last.range.end;
        let mut new_spans = Vec::with_capacity(self.spans.len() + restored.len());
        let mut inserted = false;

        for span in self.spans.drain(..) {
            if span.range.end <= range.start {
                new_spans.push(span);
            } else if span.range.start >= range.end {
                if !inserted {
                    new_spans.extend(restored.iter().cloned());
                    inserted = true;
                }
                new_spans.push(span);
            } else {
                if span.range.start < range.start {
                    new_spans.push(StyleSpan {
                        range: span.range.start..range.start,
                        style: span.style.clone(),
                    });
                }
                if !inserted {
                    new_spans.extend(restored.iter().cloned());
                    inserted = true;
                }
                if span.range.end > range.end {
                    new_spans.push(StyleSpan {
                        range: range.end..span.range.end,
                        style: span.style,
                    });
                }
            }
        }
        if !inserted {
            new_spans.extend(restored.iter().cloned());
        }
        self.spans = new_spans;
        self.normalize();
    }

    pub fn slice(&self, range: Range<usize>) -> InlineContent {
        assert!(self.text.is_char_boundary(range.start));
        assert!(self.text.is_char_boundary(range.end));
        let text = self.text[range.clone()].to_string();
        let mut spans = Vec::new();
        for span in &self.spans {
            if span.range.end <= range.start || span.range.start >= range.end {
                continue;
            }
            let s = span.range.start.max(range.start) - range.start;
            let e = span.range.end.min(range.end) - range.start;
            if s < e {
                spans.push(StyleSpan {
                    range: s..e,
                    style: span.style.clone(),
                });
            }
        }
        let mut objects = Vec::new();
        let mut max_id = 0u64;
        for obj in &self.objects {
            if obj.byte_offset >= range.start && obj.byte_offset < range.end {
                max_id = max_id.max(obj.id.0);
                objects.push(InlineObjectEntry {
                    id: obj.id,
                    byte_offset: obj.byte_offset - range.start,
                    object: obj.object.clone(),
                });
            }
        }
        let mut out = InlineContent {
            text,
            spans,
            objects,
            utf16_len: 0,
            is_ascii: true,
            next_object_id: max_id + 1,
        };
        out.normalize();
        out
    }

    pub fn normalize(&mut self) {
        self.is_ascii = self.text.is_ascii();
        self.utf16_len = if self.is_ascii {
            self.text.len()
        } else {
            self.text.encode_utf16().count()
        };
        self.merge_adjacent_spans();
    }

    fn merge_adjacent_spans(&mut self) {
        let mut write = 0usize;
        let len = self.spans.len();
        for read in 0..len {
            let span = std::mem::replace(
                &mut self.spans[read],
                StyleSpan {
                    range: 0..0,
                    style: InlineStyle::default(),
                },
            );
            if span.range.is_empty() {
                continue;
            }
            if write > 0
                && self.spans[write - 1].range.end == span.range.start
                && self.spans[write - 1].style == span.style
            {
                self.spans[write - 1].range.end = span.range.end;
            } else {
                self.spans[write] = span;
                write += 1;
            }
        }
        self.spans.truncate(write);
    }
}
