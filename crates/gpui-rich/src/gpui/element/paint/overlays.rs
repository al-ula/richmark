use super::*;
use std::rc::{Rc, Weak};

pub(in super::super) fn paint_selected_image_handles(
    selected: &SelectedImageOverlay,
    theme: &RichTheme,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let active_rect = selected.preview_rect.unwrap_or(selected.canvas_rect);
    let top_left = to_window(active_rect.x, active_rect.y);
    let bounds = Bounds::new(
        top_left,
        size(px(active_rect.width), px(active_rect.height)),
    );

    if selected.preview_rect.is_some() {
        window.paint_quad(quad(
            bounds,
            Corners::all(px(theme.ui.control_radius)),
            theme.ui.handle_border.alpha(0.08),
            Edges::all(px(1.5)),
            theme.ui.handle_border,
            BorderStyle::Dashed,
        ));
    } else {
        window.paint_quad(quad(
            bounds,
            Corners::all(px(theme.ui.control_radius)),
            gpui_kit::transparent_black(),
            Edges::all(px(1.5)),
            theme.ui.handle_border,
            BorderStyle::Solid,
        ));
    }

    for (_, handle_rect) in image_resize_handle_rects(active_rect) {
        let origin = to_window(handle_rect.x, handle_rect.y);
        window.paint_quad(quad(
            Bounds::new(origin, size(px(handle_rect.width), px(handle_rect.height))),
            Corners::all(px(2.0)),
            theme.ui.handle_background,
            Edges::all(px(1.5)),
            theme.ui.handle_border,
            BorderStyle::Solid,
        ));
    }

    if let Some(label) = &selected.preview_label {
        let badge_w = (label.len() as f32) * 6.5 + 14.0;
        let badge_h = 20.0;
        let badge_origin = to_window(
            active_rect.x + (active_rect.width - badge_w) * 0.5,
            active_rect.bottom() + 6.0,
        );
        window.paint_quad(quad(
            Bounds::new(badge_origin, size(px(badge_w), px(badge_h))),
            Corners::all(px(theme.ui.control_radius)),
            theme.ui.primary_background,
            Edges::all(px(0.0)),
            gpui_kit::transparent_black(),
            BorderStyle::Solid,
        ));
        let text_origin = to_window(
            active_rect.x + (active_rect.width - badge_w) * 0.5 + 7.0,
            active_rect.bottom() + 9.0,
        );
        paint_small_label(
            label,
            text_origin,
            11.0,
            theme.ui.primary_foreground,
            &theme.ui.font_family,
            window,
            cx,
        );
    }
}

pub(in super::super) fn build_smart_chip_popover_element(
    popover: &ActiveSmartChipPopover,
    theme: &RichTheme,
    view: Entity<RichDocumentView>,
    width_px: f32,
    height_px: f32,
) -> AnyElement {
    let chip_colors = theme.blocks.smart_chips.for_kind(popover.kind);
    let badge_label = match popover.kind {
        ChipKind::Person => "Person",
        ChipKind::Date => "Date",
        ChipKind::Document => "Document",
        ChipKind::Tag => "Tag",
    };
    let label_for_copy = popover.label.clone();
    let view_for_copy = view.clone();
    let view_for_close = view;
    let accent_border = popover
        .accent
        .map(rgba_to_hsla)
        .unwrap_or(chip_colors.border);
    let hover_bg = theme.ui.control_hover_background;
    let pad_sm = theme.ui.spacing_sm;
    let pad_xs = theme.ui.spacing_xs;
    let text_xs = theme.ui.text_xs;
    let text_sm = theme.ui.text_sm;

    div()
        .id("rich-smart-chip-popover")
        .w(px(width_px))
        .h(px(height_px))
        .p(px((pad_sm * 1.25).max(8.0)))
        .font_family(theme.ui.font_family.clone())
        .rounded(px(theme.ui.popover_radius))
        .bg(theme.ui.popover_background)
        .border_1()
        .border_color(theme.ui.popover_border)
        .shadow(theme.ui.popover_shadow.clone())
        .flex()
        .flex_col()
        .justify_between()
        .on_mouse_down(MouseButton::Left, |_, _window, cx| {
            cx.stop_propagation();
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px((pad_xs * 1.5).max(4.0)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px((pad_xs * 1.5).max(4.0)))
                        .child(
                            div()
                                .px(px((pad_xs * 1.5).max(4.0)))
                                .py(px(1.5))
                                .rounded(px(theme.ui.pill_radius))
                                .bg(chip_colors.background)
                                .border_1()
                                .border_color(accent_border)
                                .text_size(px((text_xs - 0.5).max(9.0)))
                                .text_color(chip_colors.text)
                                .child(badge_label),
                        )
                        .child(
                            div()
                                .text_size(px(text_sm))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(theme.canvas.text)
                                .child(popover.label.clone()),
                        ),
                )
                .child(
                    gpui_kit::base::Button::new("rich-chip-popover-close")
                        .focusable(false)
                        .accessibility_label("Close")
                        .px(px((pad_xs * 1.25).max(4.0)))
                        .py(px(2.0))
                        .rounded(px(theme.ui.control_radius))
                        .text_size(px(text_xs))
                        .text_color(theme.ui.control_foreground)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover_bg))
                        .on_click(move |_, _window, cx| {
                            view_for_close.update(cx, |this, cx| {
                                this.dismiss_chip_popover(cx);
                            });
                        })
                        .child("×"),
                ),
        )
        .child(
            div().flex().items_center().justify_end().child(
                gpui_kit::base::Button::new("rich-chip-popover-copy")
                    .focusable(false)
                    .px(px(pad_sm))
                    .py(px((pad_xs * 0.75).max(2.0)))
                    .rounded(px(theme.ui.control_radius))
                    .bg(theme.ui.control_background)
                    .border_1()
                    .border_color(theme.ui.control_border)
                    .text_size(px(text_xs))
                    .text_color(theme.canvas.text)
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_bg))
                    .on_click(move |_, _window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(label_for_copy.clone()));
                        view_for_copy.update(cx, |this, cx| {
                            this.dismiss_chip_popover(cx);
                        });
                    })
                    .child("Copy"),
            ),
        )
        .into_any_element()
}

pub(in super::super) fn paint_decoration_overlay(
    overlay: &PrepaintDecorationOverlay,
    zoom: f32,
    theme: &RichTheme,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    match overlay {
        PrepaintDecorationOverlay::GhostText {
            anchor_rect,
            font_size_px,
            text,
            color,
        } => {
            if text.is_empty() {
                return;
            }
            let ghost_color = color
                .map(|rgba| theme.resolve_text_color(rgba))
                .unwrap_or_else(|| theme.canvas.muted_text.alpha(0.65));
            let origin = to_window(anchor_rect.x, anchor_rect.y);
            paint_small_label(
                text,
                origin,
                *font_size_px,
                ghost_color,
                &theme.ui.font_family,
                window,
                cx,
            );
        }
        PrepaintDecorationOverlay::RemoteCaret {
            caret_rect,
            color,
            label,
        } => {
            let caret_hsla = rgba_to_hsla(*color);
            let top_left = to_window(caret_rect.x.round(), caret_rect.y.round());
            window.paint_quad(fill(
                Bounds::new(top_left, size(px(2.0), px(caret_rect.height.max(12.0)))),
                caret_hsla,
            ));
            if let Some(name) = label
                && !name.is_empty()
            {
                let badge_font_px = pt_to_px(8.5, zoom).max(9.0);
                let run = TextRun {
                    len: name.len(),
                    font: gpui_kit::font(theme.ui.font_family.clone()),
                    color: theme.canvas.inverse_text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(name.clone()),
                    px(badge_font_px),
                    &[run],
                    None,
                );
                let text_width: f32 = shaped.width.into();
                let badge_height = badge_font_px + 4.0;
                let badge_width = text_width + 8.0;
                let badge_origin = to_window(
                    caret_rect.x.round(),
                    (caret_rect.y - badge_height).max(0.0).round(),
                );
                window.paint_quad(quad(
                    Bounds::new(badge_origin, size(px(badge_width), px(badge_height))),
                    Corners::all(px(theme.ui.control_radius)),
                    caret_hsla,
                    Edges::all(px(0.0)),
                    gpui_kit::transparent_black(),
                    BorderStyle::Solid,
                ));
                let text_origin = to_window(
                    caret_rect.x.round() + 4.0,
                    (caret_rect.y - badge_height + 1.0).max(0.0).round(),
                );
                if let Err(error) = shaped.paint(
                    text_origin,
                    px(badge_height),
                    gpui_kit::TextAlign::Left,
                    None,
                    window,
                    cx,
                ) {
                    eprintln!("rich-gpui: failed to paint remote caret badge: {error}");
                }
            }
        }
    }
}

pub(in super::super) fn paint_ime_preedit(
    overlay: &PrepaintPreedit,
    theme: &RichTheme,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let text = overlay.preedit.text.as_str();
    if text.is_empty() {
        return;
    }
    let font_size_px = overlay.font_size_px;
    let run = TextRun {
        len: text.len(),
        font: gpui_kit::font(theme.ui.font_family.clone()),
        color: theme.canvas.text,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window.text_system().shape_line(
        SharedString::from(text.to_owned()),
        px(font_size_px),
        &[run],
        None,
    );
    let shaped_width: f32 = shaped.width.into();
    let height = overlay.anchor_rect.height.max(font_size_px * 1.25);
    let pad_x = 2.0;
    let origin = to_window(overlay.anchor_rect.x, overlay.anchor_rect.y);
    let pill_bounds = Bounds::new(
        point(origin.x - px(pad_x), origin.y),
        size(px(shaped_width + 2.0 * pad_x), px(height)),
    );
    let pill_background = if theme.canvas.surface_background.a > 0.0 {
        theme.canvas.surface_background
    } else {
        theme.ui.popover_background
    };
    window.paint_quad(quad(
        pill_bounds,
        Corners::all(px(2.0)),
        pill_background,
        Edges::all(px(0.0)),
        gpui_kit::transparent_black(),
        BorderStyle::Solid,
    ));

    if let Err(error) = shaped.paint(
        origin,
        px(height),
        gpui_kit::TextAlign::Left,
        None,
        window,
        cx,
    ) {
        eprintln!("rich-gpui: failed to paint IME preedit: {error}");
    }

    let underline_y = overlay.anchor_rect.y + height - 2.0;
    window.paint_underline(
        to_window(overlay.anchor_rect.x, underline_y),
        px(shaped_width.max(4.0)),
        &UnderlineStyle {
            thickness: px(1.5),
            color: Some(theme.canvas.caret_color),
            wavy: false,
        },
    );

    let caret_byte = overlay.preedit.selected_range.end.min(text.len());
    let caret_offset_x: f32 = shaped.x_for_index(caret_byte).into();
    window.paint_quad(fill(
        Bounds::new(
            to_window(
                (overlay.anchor_rect.x + caret_offset_x).round(),
                overlay.anchor_rect.y.round(),
            ),
            size(px(theme.canvas.caret_width.max(1.0)), px(height)),
        ),
        theme.canvas.caret_color,
    ));
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ChromeLabelKey {
    text: String,
    font_size_centipx: u32,
    color_bits: [u32; 4],
    font_family: SharedString,
    scale_centi: u32,
}

struct ChromeLabelCache {
    text_system: Weak<gpui_kit::WindowTextSystem>,
    entries: HashMap<ChromeLabelKey, Arc<gpui_kit::ShapedLine>>,
    order: std::collections::VecDeque<ChromeLabelKey>,
}

impl ChromeLabelCache {
    const MAX_ENTRIES: usize = 512;

    fn new() -> Self {
        Self {
            text_system: Weak::new(),
            entries: HashMap::with_capacity(128),
            order: std::collections::VecDeque::with_capacity(128),
        }
    }

    fn use_text_system(&mut self, text_system: &Rc<gpui_kit::WindowTextSystem>) {
        let current = Rc::downgrade(text_system);
        if !Weak::ptr_eq(&self.text_system, &current) {
            // Shaped lines carry font IDs owned by the text system that shaped them.
            self.entries.clear();
            self.order.clear();
            self.text_system = current;
        }
    }

    fn get(&mut self, key: &ChromeLabelKey) -> Option<Arc<gpui_kit::ShapedLine>> {
        let value = self.entries.get(key).cloned()?;
        if self.order.back() != Some(key) {
            self.order.retain(|existing| existing != key);
            self.order.push_back(key.clone());
        }
        Some(value)
    }

    fn insert(&mut self, key: ChromeLabelKey, value: Arc<gpui_kit::ShapedLine>) {
        if self.entries.contains_key(&key) {
            self.order.retain(|existing| existing != &key);
        } else if self.entries.len() >= Self::MAX_ENTRIES
            && let Some(evicted) = self.order.pop_front()
        {
            self.entries.remove(&evicted);
        }
        self.entries.insert(key.clone(), value);
        self.order.push_back(key);
    }
}

pub(in super::super) fn shape_small_label(
    text: &str,
    font_size_px: f32,
    color: Hsla,
    font_family: &SharedString,
    window: &mut Window,
) -> Arc<gpui_kit::ShapedLine> {
    thread_local! {
        static LABEL_CACHE: std::cell::RefCell<ChromeLabelCache> =
            std::cell::RefCell::new(ChromeLabelCache::new());
    }

    let key = ChromeLabelKey {
        text: text.to_owned(),
        font_size_centipx: (font_size_px * 100.0).round() as u32,
        color_bits: [
            color.h.to_bits(),
            color.s.to_bits(),
            color.l.to_bits(),
            color.a.to_bits(),
        ],
        font_family: font_family.clone(),
        scale_centi: (window.scale_factor() * 100.0).round() as u32,
    };

    if let Some(cached) = LABEL_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.use_text_system(window.text_system());
        cache.get(&key)
    }) {
        return cached;
    }

    let run = TextRun {
        len: text.len(),
        font: gpui_kit::font(font_family.clone()),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = Arc::new(window.text_system().shape_line(
        SharedString::from(key.text.clone()),
        px(font_size_px),
        &[run],
        None,
    ));
    LABEL_CACHE.with(|cache| cache.borrow_mut().insert(key, Arc::clone(&shaped)));
    shaped
}

pub(in super::super) fn paint_small_label(
    text: &str,
    origin: Point<Pixels>,
    font_size_px: f32,
    color: Hsla,
    font_family: &SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    if text.is_empty() {
        return;
    }
    let shaped = shape_small_label(text, font_size_px, color, font_family, window);
    if let Err(error) = shaped.paint(
        origin,
        px(font_size_px * 1.25),
        gpui_kit::TextAlign::Left,
        None,
        window,
        cx,
    ) {
        eprintln!("rich-gpui: failed to paint label: {error}");
    }
}
