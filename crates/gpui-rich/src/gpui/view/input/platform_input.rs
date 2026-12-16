use super::*;

impl EntityInputHandler for RichDocumentView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let (_, _, effective_text) = self.ime_active_block_text()?;
        let start = utf16_to_utf8_offset(&effective_text, range_utf16.start);
        let end = utf16_to_utf8_offset(&effective_text, range_utf16.end).max(start);
        adjusted_range.replace(
            utf8_to_utf16_offset(&effective_text, start)
                ..utf8_to_utf16_offset(&effective_text, end),
        );
        effective_text.get(start..end).map(ToOwned::to_owned)
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if !self.policy.editing.enabled && !ignore_disabled_input {
            return None;
        }
        let (block_id, committed, effective_text) = self.ime_active_block_text()?;
        if let Some(preedit) = self.ime_preedit.as_ref()
            && preedit.block_id == block_id
        {
            let start = preedit.replace_range.start + preedit.selected_range.start;
            let end = preedit.replace_range.start + preedit.selected_range.end;
            return Some(UTF16Selection {
                range: utf8_to_utf16_offset(&effective_text, start)
                    ..utf8_to_utf16_offset(&effective_text, end),
                reversed: false,
            });
        }

        let (anchor, focus, _) = self.active_text_selection()?;
        let (start, end, reversed) = if anchor.leaf_block_id() == Some(block_id) {
            if anchor.offset <= focus.offset {
                (
                    anchor.offset.min(committed.len()),
                    focus.offset.min(committed.len()),
                    false,
                )
            } else {
                (
                    focus.offset.min(committed.len()),
                    anchor.offset.min(committed.len()),
                    true,
                )
            }
        } else {
            let clamped = focus.offset.min(committed.len());
            (clamped, clamped, false)
        };
        Some(UTF16Selection {
            range: utf8_to_utf16_offset(&committed, start)..utf8_to_utf16_offset(&committed, end),
            reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let preedit = self.ime_preedit.as_ref()?;
        let (block_id, _, effective_text) = self.ime_active_block_text()?;
        if preedit.block_id != block_id {
            return None;
        }
        let start = preedit.replace_range.start.min(effective_text.len());
        let end = (start + preedit.text.len()).min(effective_text.len());
        Some(
            utf8_to_utf16_offset(&effective_text, start)
                ..utf8_to_utf16_offset(&effective_text, end),
        )
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(preedit) = self.ime_preedit.take() else {
            return;
        };
        if preedit.text.is_empty() {
            cx.notify();
            return;
        }
        self.commit_input_range(preedit.block_id, preedit.replace_range, preedit.text, cx);
    }

    fn paste(&mut self, item: ClipboardItem, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.policy.editing.enabled {
            return;
        }
        self.ime_preedit = None;
        self.paste_clipboard_item(&item, false, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.policy.editing.enabled {
            return;
        }
        let has_explicit_range = range_utf16.is_some();
        let existing_preedit = self.ime_preedit.take();
        if !has_explicit_range && existing_preedit.is_none() {
            self.dispatch_command(RichCommand::InsertText(new_text.to_owned()), cx);
            return;
        }
        let active_info = self.ime_active_block_text();

        let target = active_info.and_then(|(block_id, committed, effective_text)| {
            let range = if let Some(u16_range) = range_utf16 {
                let eff_start = utf16_to_utf8_offset(&effective_text, u16_range.start);
                let eff_end = utf16_to_utf8_offset(&effective_text, u16_range.end).max(eff_start);
                Some(Self::map_effective_range_to_committed(
                    eff_start..eff_end,
                    existing_preedit.as_ref().filter(|p| p.block_id == block_id),
                    committed.len(),
                ))
            } else {
                existing_preedit
                    .as_ref()
                    .filter(|p| p.block_id == block_id)
                    .map(|p| p.replace_range.clone())
            }?;
            Some((block_id, range))
        });

        if let Some((block_id, range)) = target {
            self.commit_input_range(block_id, range, new_text.to_owned(), cx);
        }
        if existing_preedit.is_some() {
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.policy.editing.enabled {
            return;
        }
        self.history.break_coalescing();
        let Some((block_id, committed, effective_text)) = self.ime_active_block_text() else {
            return;
        };
        let existing_preedit = self
            .ime_preedit
            .as_ref()
            .filter(|preedit| preedit.block_id == block_id)
            .cloned();

        let replace_range = if let Some(u16_range) = range_utf16 {
            let eff_start = utf16_to_utf8_offset(&effective_text, u16_range.start);
            let eff_end = utf16_to_utf8_offset(&effective_text, u16_range.end).max(eff_start);
            Self::map_effective_range_to_committed(
                eff_start..eff_end,
                existing_preedit.as_ref(),
                committed.len(),
            )
        } else if let Some(preedit) = existing_preedit {
            preedit.replace_range
        } else if let Some((anchor, focus, _)) = self.active_text_selection() {
            if anchor.leaf_block_id() == Some(block_id) {
                let start = anchor.offset.min(focus.offset).min(committed.len());
                let end = anchor.offset.max(focus.offset).min(committed.len());
                start..end
            } else {
                let clamped = focus.offset.min(committed.len());
                clamped..clamped
            }
        } else {
            return;
        };

        if new_text.is_empty() {
            self.ime_preedit = None;
            self.refresh_source_reveal();
            self.reset_caret_blink(cx);
            cx.notify();
            return;
        }

        let selected_range = match new_selected_range_utf16 {
            Some(sel_u16) => {
                let start = utf16_to_utf8_offset(new_text, sel_u16.start);
                let end = utf16_to_utf8_offset(new_text, sel_u16.end).max(start);
                start..end
            }
            None => new_text.len()..new_text.len(),
        };

        self.ime_preedit = Some(ImePreedit {
            block_id,
            replace_range,
            text: new_text.to_owned(),
            selected_range,
        });
        self.refresh_source_reveal();
        self.reset_caret_blink(cx);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (block_id, committed, effective_text) = self.ime_active_block_text()?;
        let eff_start = utf16_to_utf8_offset(&effective_text, range_utf16.start);
        let eff_end = utf16_to_utf8_offset(&effective_text, range_utf16.end).max(eff_start);
        let committed_range = Self::map_effective_range_to_committed(
            eff_start..eff_end,
            self.ime_preedit
                .as_ref()
                .filter(|preedit| preedit.block_id == block_id),
            committed.len(),
        );

        let viewport_width: f32 = bounds.size.width.into();
        let mut shaper = GpuiShaper::with_extensions(window, &self.extensions)
            .with_components(&self.document.components)
            .with_optional_font_resolver(self.font_resolver.as_deref())
            .with_ui_font_family(self.last_ui_font_family.clone())
            .with_image_assets(&self.asset_cache, self.asset_provider.is_some())
            .with_image_dimensions(&self.premeasurement.image_dimensions);
        let canvas_rect = self.flow.range_bounds_in_block(
            block_id,
            committed_range,
            &self.document,
            viewport_width.max(200.0),
            self.zoom,
            &mut shaper,
        )?;
        let origin_x: f32 = bounds.origin.x.into();
        let origin_y: f32 = bounds.origin.y.into();
        Some(Bounds::new(
            point(
                px(origin_x + canvas_rect.x - self.scroll_x),
                px(origin_y + canvas_rect.y - self.scroll_y),
            ),
            size(
                px(canvas_rect.width.max(2.0)),
                px(canvas_rect.height.max(14.0)),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: GpuiPoint<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (active_block_id, committed, _) = self.ime_active_block_text()?;
        let canvas_point = self.window_point_to_canvas(position);
        let viewport_width: f32 = self.last_viewport_bounds.size.width.into();
        let mut shaper = GpuiShaper::with_extensions(window, &self.extensions)
            .with_components(&self.document.components)
            .with_optional_font_resolver(self.font_resolver.as_deref())
            .with_ui_font_family(self.last_ui_font_family.clone())
            .with_image_assets(&self.asset_cache, self.asset_provider.is_some())
            .with_image_dimensions(&self.premeasurement.image_dimensions);
        let hit = self.flow.hit_test_canvas(
            canvas_point,
            &self.document,
            viewport_width.max(200.0),
            self.zoom,
            &mut shaper,
        )?;
        if hit.pos.leaf_block_id() != Some(active_block_id) {
            return None;
        }
        Some(utf8_to_utf16_offset(&committed, hit.pos.offset))
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((block_id, committed, effective_text)) = self.ime_active_block_text() else {
            return;
        };
        let eff_start = utf16_to_utf8_offset(&effective_text, range_utf16.start);
        let eff_end = utf16_to_utf8_offset(&effective_text, range_utf16.end).max(eff_start);
        let committed_range = Self::map_effective_range_to_committed(
            eff_start..eff_end,
            self.ime_preedit
                .as_ref()
                .filter(|preedit| preedit.block_id == block_id),
            committed.len(),
        );
        if let (Some(anchor), Some(focus)) = (
            self.document
                .doc_pos_for_block(block_id, committed_range.start),
            self.document
                .doc_pos_for_block(block_id, committed_range.end),
        ) {
            self.dispatch_command(
                RichCommand::SetSelection(Some(Box::new(DocumentSelection::Text {
                    anchor,
                    focus,
                    affinity: Affinity::Downstream,
                    goal_x: None,
                    stored_marks: None,
                }))),
                cx,
            );
        }
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (_, _, effective_text) = self.ime_active_block_text()?;
        Some(effective_text.encode_utf16().count())
    }
}

fn utf8_to_utf16_offset(text: &str, byte_offset: usize) -> usize {
    let mut clamped = byte_offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    text.get(..clamped)
        .map(|prefix| prefix.encode_utf16().count())
        .unwrap_or(0)
}

fn utf16_to_utf8_offset(text: &str, utf16_offset: usize) -> usize {
    let mut units = 0usize;
    for (byte_index, character) in text.char_indices() {
        if units >= utf16_offset {
            return byte_index;
        }
        units += character.len_utf16();
    }
    text.len()
}

pub(in super::super) fn previous_grapheme_boundary(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    text.get(..clamped)
        .and_then(|prefix| prefix.grapheme_indices(true).next_back())
        .map(|(index, _)| index)
        .unwrap_or(0)
}

pub(in super::super) fn next_grapheme_boundary(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    text.get(clamped..)
        .and_then(|suffix| suffix.graphemes(true).next())
        .map(|grapheme| clamped + grapheme.len())
        .unwrap_or(text.len())
}

pub(in super::super) fn previous_word_boundary(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    let Some(prefix) = text.get(..clamped) else {
        return 0;
    };
    let mut candidates = prefix.split_word_bound_indices().rev();
    for (start, segment) in &mut candidates {
        if !segment.chars().all(char::is_whitespace) {
            return start;
        }
    }
    0
}

pub(in super::super) fn next_word_boundary(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    let Some(suffix) = text.get(clamped..) else {
        return text.len();
    };
    for (start, segment) in suffix.split_word_bound_indices() {
        if !segment.chars().all(char::is_whitespace) {
            return clamped + start + segment.len();
        }
    }
    text.len()
}
