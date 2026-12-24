use super::*;
use gpui_kit::StatefulInteractiveElement as _;

impl Render for RichDocumentView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.active_theme(cx);
        let scrollbar_visibility = theme.scrollbar.visibility;
        let scrollbar_overlay = (scrollbar_visibility != ScrollbarVisibility::Hidden).then(|| {
            let mut scrollbar = Scrollbar::new(&self.scrollbar_handle)
                .id(("rich-document-scrollbar", cx.entity_id()))
                .axis(ScrollbarAxis::Both)
                .viewport_from_layout();
            if scrollbar_visibility == ScrollbarVisibility::Always {
                scrollbar = scrollbar.mode(ScrollbarMode::Always);
            } else if !self.follow_app_theme {
                let thumb = theme.scrollbar.thumb;
                let track = theme.scrollbar.track;
                let width = px(theme.scrollbar.width.max(2.0));
                let radius = px(theme.scrollbar.radius.max(0.0));
                scrollbar = scrollbar.mode(ScrollbarMode::Hover).styles(move |styles| {
                    let styles = styles
                        .thumb(|style| style.bg(thumb).width(width).radius(radius))
                        .thumb_hover(|style| {
                            style
                                .bg(thumb.alpha((thumb.a + 0.18).min(1.0)))
                                .width(width + px(2.0))
                                .radius(radius)
                        })
                        .thumb_active(|style| {
                            style
                                .bg(thumb.alpha((thumb.a + 0.30).min(1.0)))
                                .width(width + px(2.0))
                                .radius(radius)
                        });
                    if let Some(track_color) = track {
                        styles.track(|style| style.bg(track_color))
                    } else {
                        styles
                    }
                });
            }
            div().absolute().inset_0().child(scrollbar)
        });

        div()
            .id(("rich-document-view", cx.entity_id()))
            .relative()
            .size_full()
            .key_context(RICH_DOCUMENT_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                if !hovered {
                    let changed = this.hovered_image.is_some()
                        || this.hovered_image_handle.is_some()
                        || this.hovered_code_block.is_some()
                        || this.hovered_code_copy.is_some()
                        || this.hovered_code_delete.is_some()
                        || this.hovered_code_language.is_some()
                        || this.hovered_horizontal_rule.is_some()
                        || this.hovered_pointer
                        || this.hovered_link;
                    if changed {
                        this.hovered_image = None;
                        this.hovered_image_handle = None;
                        this.hovered_code_block = None;
                        this.hovered_code_copy = None;
                        this.hovered_code_delete = None;
                        this.hovered_code_language = None;
                        this.hovered_horizontal_rule = None;
                        this.hovered_pointer = false;
                        this.hovered_link = false;
                        cx.notify();
                    }
                    if !this.table_controls.column_toolbar_hovered
                        && !this.table_controls.row_handle_hovered
                        && this.table_controls.active_row_menu.is_none()
                    {
                        this.dismiss_table_controls(cx);
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &Copy, _window, cx| {
                this.dispatch_command(RichCommand::CopySelection, cx);
            }))
            .on_action(cx.listener(|this, _: &Cut, _window, cx| {
                if !this.policy.editing.enabled {
                    return;
                }
                if this.dispatch_command(RichCommand::CopySelection, cx) == CommandOutcome::Executed
                {
                    this.dispatch_command(
                        RichCommand::Delete {
                            direction: MoveDirection::Backward,
                            unit: MoveUnit::Grapheme,
                        },
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                this.handle_paste_action(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PastePlainText, window, cx| {
                this.handle_paste_action(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _window, cx| {
                this.dispatch_command(RichCommand::SelectAll, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearSelection, window, cx| {
                if this.cancel_canvas_drag(cx) {
                    return;
                }
                if this.route_overlay_key(OverlayKeyAction::Escape, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(RichCommand::ClearSelection, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::ZoomIn, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(RichCommand::AdjustZoom(0.1), cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::ZoomOut, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(RichCommand::AdjustZoom(-0.1), cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomReset, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::ZoomReset, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(RichCommand::ResetZoom, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleDebugOverlay, _window, cx| {
                this.dispatch_command(RichCommand::ToggleDebugOverlay, cx);
            }))
            .on_action(cx.listener(|this, _: &Undo, _window, cx| {
                this.dispatch_command(RichCommand::Undo, cx);
            }))
            .on_action(cx.listener(|this, _: &Redo, _window, cx| {
                this.dispatch_command(RichCommand::Redo, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveLeft, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::Left, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::Grapheme,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveRight, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::Right, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::Grapheme,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::Up, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Up,
                        unit: MoveUnit::Line,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::Down, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Down,
                        unit: MoveUnit::Line,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::Grapheme,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectRight, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::Grapheme,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectUp, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Up,
                        unit: MoveUnit::Line,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectDown, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Down,
                        unit: MoveUnit::Line,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveWordLeft, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::Word,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveWordRight, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::Word,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectWordLeft, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::Word,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectWordRight, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::Word,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveLineStart, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::LineBoundary,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveLineEnd, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::LineBoundary,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectLineStart, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::LineBoundary,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectLineEnd, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::LineBoundary,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveDocStart, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::DocumentBoundary,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &MoveDocEnd, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::DocumentBoundary,
                        extend_selection: false,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectDocStart, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::DocumentBoundary,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &SelectDocEnd, _window, cx| {
                this.dispatch_command(
                    RichCommand::MoveCaret {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::DocumentBoundary,
                        extend_selection: true,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &Backspace, _window, cx| {
                this.dispatch_command(
                    RichCommand::Delete {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::Grapheme,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &Delete, _window, cx| {
                this.dispatch_command(
                    RichCommand::Delete {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::Grapheme,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &BackspaceWord, _window, cx| {
                this.dispatch_command(
                    RichCommand::Delete {
                        direction: MoveDirection::Backward,
                        unit: MoveUnit::Word,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &DeleteWord, _window, cx| {
                this.dispatch_command(
                    RichCommand::Delete {
                        direction: MoveDirection::Forward,
                        unit: MoveUnit::Word,
                    },
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &Enter, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::Enter, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.dispatch_command(RichCommand::SplitBlock, cx);
            }))
            .on_action(cx.listener(|this, _: &ExitBlock, _window, cx| {
                this.dispatch_command(RichCommand::ExitBlock, cx);
            }))
            .on_action(cx.listener(|this, _: &SoftBreak, _window, cx| {
                this.dispatch_command(RichCommand::InsertSoftBreak, cx);
            }))
            .on_action(cx.listener(|this, _: &Indent, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::Tab, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.handle_tab_action(true, cx);
            }))
            .on_action(cx.listener(|this, _: &Outdent, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::ShiftTab, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.handle_tab_action(false, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBold, _window, cx| {
                this.dispatch_command(RichCommand::ToggleMark(MarkKind::Bold), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleItalic, _window, cx| {
                this.dispatch_command(RichCommand::ToggleMark(MarkKind::Italic), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleUnderline, _window, cx| {
                this.dispatch_command(RichCommand::ToggleMark(MarkKind::Underline), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleStrikethrough, _window, cx| {
                this.dispatch_command(RichCommand::ToggleMark(MarkKind::Strikethrough), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleInlineCode, _window, cx| {
                this.dispatch_command(RichCommand::ToggleMark(MarkKind::InlineCode), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSuperscript, _window, cx| {
                this.dispatch_command(RichCommand::ToggleMark(MarkKind::Superscript), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSubscript, _window, cx| {
                this.dispatch_command(RichCommand::ToggleMark(MarkKind::Subscript), cx);
            }))
            .on_action(cx.listener(|this, _: &SetHeading1, _window, cx| {
                this.dispatch_command(RichCommand::SetHeading(Some(1)), cx);
            }))
            .on_action(cx.listener(|this, _: &SetHeading2, _window, cx| {
                this.dispatch_command(RichCommand::SetHeading(Some(2)), cx);
            }))
            .on_action(cx.listener(|this, _: &SetHeading3, _window, cx| {
                this.dispatch_command(RichCommand::SetHeading(Some(3)), cx);
            }))
            .on_action(cx.listener(|this, _: &SetParagraph, _window, cx| {
                this.dispatch_command(RichCommand::SetHeading(None), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBulletList, _window, cx| {
                this.dispatch_command(RichCommand::ToggleList(ListKind::Bullet), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleOrderedList, _window, cx| {
                this.dispatch_command(
                    RichCommand::ToggleList(ListKind::Ordered(NumberStyle::Decimal)),
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ToggleChecklist, _window, cx| {
                this.dispatch_command(RichCommand::ToggleList(ListKind::Checklist), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBlockquote, _window, cx| {
                this.dispatch_command(RichCommand::ToggleBlockquote, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleCodeBlock, _window, cx| {
                this.dispatch_command(RichCommand::ToggleCodeBlock, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertHorizontalRule, _window, cx| {
                this.dispatch_command(RichCommand::InsertHorizontalRule, cx);
            }))
            .on_action(cx.listener(|this, _: &AlignLeft, _window, cx| {
                this.dispatch_command(RichCommand::SetTextAlign(TextAlign::Left), cx);
            }))
            .on_action(cx.listener(|this, _: &AlignCenter, _window, cx| {
                this.dispatch_command(RichCommand::SetTextAlign(TextAlign::Center), cx);
            }))
            .on_action(cx.listener(|this, _: &AlignRight, _window, cx| {
                this.dispatch_command(RichCommand::SetTextAlign(TextAlign::Right), cx);
            }))
            .on_action(cx.listener(|this, _: &AlignJustify, _window, cx| {
                this.dispatch_command(RichCommand::SetTextAlign(TextAlign::Justify), cx);
            }))
            .on_action(cx.listener(|this, _: &ClearFormatting, _window, cx| {
                this.dispatch_command(RichCommand::ClearFormatting, cx);
            }))
            .on_action(cx.listener(|this, _: &IncreaseFontSize, _window, cx| {
                this.dispatch_command(RichCommand::AdjustFontSize(1.0), cx);
            }))
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _window, cx| {
                this.dispatch_command(RichCommand::AdjustFontSize(-1.0), cx);
            }))
            .on_action(cx.listener(|this, _: &InsertTableRowAbove, _window, cx| {
                this.dispatch_command(RichCommand::InsertTableRow { after: false }, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertTableRowBelow, _window, cx| {
                this.dispatch_command(RichCommand::InsertTableRow { after: true }, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteTableRow, _window, cx| {
                this.dispatch_command(RichCommand::DeleteTableRow, cx);
            }))
            .on_action(
                cx.listener(|this, _: &InsertTableColumnBefore, _window, cx| {
                    this.dispatch_command(RichCommand::InsertTableColumn { after: false }, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &InsertTableColumnAfter, _window, cx| {
                    this.dispatch_command(RichCommand::InsertTableColumn { after: true }, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &DeleteTableColumn, _window, cx| {
                this.dispatch_command(RichCommand::DeleteTableColumn, cx);
            }))
            .on_action(cx.listener(|this, _: &MergeTableCells, _window, cx| {
                this.dispatch_command(RichCommand::MergeTableCells, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitTableCell, _window, cx| {
                this.dispatch_command(RichCommand::SplitTableCell, cx);
            }))
            .on_action(cx.listener(|this, _: &TriggerCompletion, _window, cx| {
                this.trigger_completion(cx);
            }))
            .on_action(cx.listener(|this, _: &PageUp, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::PageUp, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.handle_page_scroll_action(true, cx);
            }))
            .on_action(cx.listener(|this, _: &PageDown, window, cx| {
                if this.route_overlay_key(OverlayKeyAction::PageDown, window, cx)
                    == OverlayKeyResult::Handled
                {
                    return;
                }
                this.handle_page_scroll_action(false, cx);
            }))
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .on_pinch(cx.listener(Self::handle_pinch))
            .on_modifiers_changed(cx.listener(|this, _, _, cx| {
                if this.hovered_link && this.policy.editing.enabled {
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::handle_context_menu))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::abort_canvas_selection))
            .on_drag_move(cx.listener(Self::handle_external_drag_move))
            .on_drop(cx.listener(Self::handle_external_drop))
            .child(RichDocumentElement::new(cx.entity()))
            .when_some(scrollbar_overlay, |container, overlay| {
                container.child(overlay)
            })
    }
}
