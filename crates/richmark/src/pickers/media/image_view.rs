#[cfg(not(target_family = "wasm"))]
use super::autocomplete::relative_path_for_document;
use super::autocomplete::{PathCandidate, complete_local_paths};
use super::chrome::{
    AutocompletePrefix, render_autocomplete_list, render_autocomplete_row, render_picker_shell,
};
use super::{IMAGE_PICKER_OVERLAY_ID, commit_image};
use crate::markdown::codec::{decode_wikilink_image_asset_id, encode_wikilink_image_asset_id};
use gpui_kit::assets::IconName;
use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Corners, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    RenderImage, Styled as _, Subscription, Task, Window, canvas, div, px,
};
use gpui_rich::gpui::{
    asset::{ImageAssetError, decode_bundled_image, decode_image_asset},
    overlay::OverlayId,
    theme::{RichTheme, UiTheme},
    view::{ImageEditRequest, RichDocumentView},
};
use gpui_rich::model::inline::{ImageAssetId, ImageAssetSource};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const MAX_AUTOCOMPLETE_ITEMS: usize = 6;
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(180);
const PREVIEW_MAX_WIDTH_PX: f32 = 272.0;
const PREVIEW_MAX_HEIGHT_PX: f32 = 104.0;

enum ImagePreviewState {
    Idle,
    Loading,
    Ready {
        source: String,
        image: Arc<RenderImage>,
        width_px: u32,
        height_px: u32,
    },
    Error,
}

pub(super) struct ImagePickerView {
    view: Entity<RichDocumentView>,
    base_dir: Option<PathBuf>,
    source_input: Entity<InputState>,
    alt_input: Entity<InputState>,
    selected_index: usize,
    autocomplete_dismissed: bool,
    suppress_source_change: bool,
    cached_path_candidates: Vec<PathCandidate>,
    path_generation: u64,
    _path_task: Option<Task<()>>,
    preview: ImagePreviewState,
    preview_generation: u64,
    _preview_task: Option<Task<()>>,
    edit_target: Option<ImageEditRequest>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ImagePickerView {
    pub(super) fn new(
        view: Entity<RichDocumentView>,
        base_dir: Option<PathBuf>,
        edit_target: Option<ImageEditRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_wikilink_image = edit_target
            .as_ref()
            .and_then(|target| decode_wikilink_image_asset_id(&target.source))
            .is_some();
        let initial_src = edit_target
            .as_ref()
            .map(|target| {
                decode_wikilink_image_asset_id(&target.source)
                    .unwrap_or(&target.source)
                    .to_owned()
            })
            .unwrap_or_default();
        let initial_alt = edit_target
            .as_ref()
            .map(|target| target.alt.clone())
            .unwrap_or_default();
        let source_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("URL or path");
            if !initial_src.is_empty() {
                state.set_value(initial_src, window, cx);
            }
            state
        });
        let alt_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Alt text (optional)");
            if !initial_alt.is_empty() {
                state.set_value(initial_alt, window, cx);
            }
            state
        });

        let source_focus = source_input.read(cx).focus_handle(cx);
        window.focus(&source_focus, cx);

        let source_sub =
            cx.subscribe_in(
                &source_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        if this.suppress_source_change {
                            this.suppress_source_change = false;
                            return;
                        }
                        this.autocomplete_dismissed = false;
                        this.selected_index = 0;
                        let source = this.source_input.read(cx).value().to_string();
                        this.schedule_path_candidates(source.clone(), cx);
                        this.schedule_preview(source, true, cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.handle_enter(window, cx),
                    _ => {}
                },
            );
        let alt_sub = cx.subscribe_in(
            &alt_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.confirm(window, cx),
                _ => {}
            },
        );

        let mut picker = Self {
            view,
            base_dir,
            source_input,
            alt_input,
            selected_index: 0,
            autocomplete_dismissed: false,
            suppress_source_change: false,
            cached_path_candidates: Vec::new(),
            path_generation: 0,
            _path_task: None,
            preview: ImagePreviewState::Idle,
            preview_generation: 0,
            _preview_task: None,
            edit_target,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![source_sub, alt_sub],
        };
        let initial_query = picker.source_input.read(cx).value().to_string();
        picker.schedule_path_candidates(initial_query.clone(), cx);
        if is_wikilink_image && !initial_query.is_empty() {
            picker.schedule_preview(initial_query, false, cx);
        }
        picker
    }

    fn schedule_path_candidates(&mut self, query: String, cx: &mut Context<Self>) {
        self.path_generation = self.path_generation.wrapping_add(1);
        let generation = self.path_generation;
        let base_dir = self.base_dir.clone();
        self._path_task = Some(cx.spawn(async move |this, cx| {
            let candidates = cx
                .background_executor()
                .spawn(async move {
                    complete_local_paths(&query, base_dir.as_deref(), true, MAX_AUTOCOMPLETE_ITEMS)
                })
                .await;
            if let Some(view) = this.upgrade() {
                view.update(cx, |picker, cx| {
                    if picker.path_generation == generation {
                        picker.cached_path_candidates = candidates;
                        cx.notify();
                    }
                });
            }
        }));
    }

    fn path_candidates(&self, window: &Window, cx: &App) -> Vec<PathCandidate> {
        if self.autocomplete_dismissed {
            return Vec::new();
        }
        let source_focused = self
            .source_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if !source_focused {
            return Vec::new();
        }
        self.cached_path_candidates.clone()
    }

    pub(super) fn move_selection(&mut self, delta: isize, window: &Window, cx: &mut Context<Self>) {
        let candidates = self.path_candidates(window, cx);
        if candidates.is_empty() {
            return;
        }
        let total = candidates.len() as isize;
        let current = self.selected_index.min(candidates.len() - 1) as isize;
        self.selected_index = (current + delta).rem_euclid(total) as usize;
        cx.notify();
    }

    fn apply_candidate(
        &mut self,
        candidate: &PathCandidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.suppress_source_change = true;
        let next_value = candidate.insert_value.clone();
        self.source_input.update(cx, |input, input_cx| {
            input.set_value(next_value.clone(), window, input_cx);
        });
        self.selected_index = 0;
        if candidate.is_directory {
            self.autocomplete_dismissed = false;
            self.schedule_path_candidates(next_value, cx);
            self.preview = ImagePreviewState::Idle;
            self._preview_task = None;
            let source_focus = self.source_input.read(cx).focus_handle(cx);
            window.focus(&source_focus, cx);
        } else {
            self.autocomplete_dismissed = true;
            self.schedule_preview(next_value, false, cx);
        }
        cx.notify();
    }

    fn handle_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let candidates = self.path_candidates(window, cx);
        if let Some(candidate) =
            candidates.get(self.selected_index.min(candidates.len().saturating_sub(1)))
        {
            self.apply_candidate(candidate, window, cx);
            return;
        }
        let source_focus = self.source_input.read(cx).focus_handle(cx);
        let alt_focus = self.alt_input.read(cx).focus_handle(cx);
        if source_focus.is_focused(window) {
            window.focus(&alt_focus, cx);
        } else {
            window.focus(&source_focus, cx);
        }
    }

    pub(super) fn handle_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let candidates = self.path_candidates(window, cx);
        if let Some(candidate) =
            candidates.get(self.selected_index.min(candidates.len().saturating_sub(1)))
        {
            self.apply_candidate(candidate, window, cx);
            return;
        }
        self.confirm(window, cx);
    }

    #[cfg(not(target_family = "wasm"))]
    fn browse_local_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select image".into()),
        });
        let window_handle = window.window_handle();
        let base_dir = self.base_dir.clone();
        cx.spawn(async move |weak_picker, async_app| {
            let selection = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                Ok(Err(error)) => {
                    eprintln!("richmark: image browse dialog failed: {error}");
                    return;
                }
                Err(error) => {
                    eprintln!("richmark: image browse dialog cancelled unexpectedly: {error}");
                    return;
                }
            };
            let Some(selected) = selection.into_iter().next() else {
                return;
            };
            let formatted = relative_path_for_document(&selected, base_dir.as_deref());
            if let Err(error) = async_app.update_window(window_handle, |_root, window, app| {
                if let Some(picker) = weak_picker.upgrade() {
                    picker.update(app, |this, cx| {
                        this.suppress_source_change = true;
                        this.source_input.update(cx, |input, input_cx| {
                            input.set_value(formatted.clone(), window, input_cx);
                        });
                        this.autocomplete_dismissed = true;
                        this.selected_index = 0;
                        this.schedule_preview(formatted, false, cx);
                        let source_focus = this.source_input.read(cx).focus_handle(cx);
                        window.focus(&source_focus, cx);
                        cx.notify();
                    });
                }
            }) {
                eprintln!("richmark: failed to apply browsed image path: {error}");
            }
        })
        .detach();
    }

    fn schedule_preview(&mut self, raw_source: String, debounce: bool, cx: &mut Context<Self>) {
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let generation = self.preview_generation;
        let trimmed = raw_source.trim().to_owned();

        if trimmed.is_empty() {
            self.preview = ImagePreviewState::Idle;
            self._preview_task = None;
            return;
        }

        let is_wikilink_image = self
            .edit_target
            .as_ref()
            .and_then(|target| decode_wikilink_image_asset_id(&target.source))
            .is_some();
        let asset_source = if is_wikilink_image {
            encode_wikilink_image_asset_id(&trimmed)
        } else {
            trimmed.clone()
        };
        let Ok(asset_id) = ImageAssetId::new(&asset_source) else {
            self.preview = ImagePreviewState::Error;
            self._preview_task = None;
            return;
        };

        let provider = match asset_id.source() {
            ImageAssetSource::Linked(_) => self.view.read(cx).asset_provider(),
            ImageAssetSource::Bundled(_) => None,
        };
        if matches!(asset_id.source(), ImageAssetSource::Linked(_)) && provider.is_none() {
            self.preview = ImagePreviewState::Error;
            self._preview_task = None;
            return;
        }

        self.preview = ImagePreviewState::Loading;
        let svg_renderer = cx.svg_renderer();
        let source_label = trimmed;
        let task = cx.spawn(async move |weak_picker, async_app| {
            if debounce {
                async_app
                    .background_executor()
                    .timer(PREVIEW_DEBOUNCE)
                    .await;
            }
            let decoded: Result<Arc<RenderImage>, ImageAssetError> = async_app
                .background_executor()
                .spawn(async move {
                    let raw = match provider {
                        Some(provider) => provider.load_image(&asset_id).await?,
                        None => decode_bundled_image(&asset_id)?,
                    };
                    decode_image_asset(&asset_id, raw, svg_renderer)
                })
                .await;

            if let Err(error) = weak_picker.update(async_app, |this, cx| {
                if this.preview_generation != generation {
                    return;
                }
                match decoded {
                    Ok(image) => {
                        let native = image.size(0);
                        this.preview = ImagePreviewState::Ready {
                            source: source_label,
                            image,
                            width_px: native.width.0.max(0) as u32,
                            height_px: native.height.0.max(0) as u32,
                        };
                    }
                    Err(_) => {
                        this.preview = ImagePreviewState::Error;
                    }
                }
                cx.notify();
            }) {
                #[cfg(target_family = "wasm")]
                log::debug!("richmark: image picker closed before preview resolved: {error}");
                #[cfg(not(target_family = "wasm"))]
                let _ = error;
            }
        });
        self._preview_task = Some(task);
    }

    pub(super) fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.source_input.read(cx).value().to_string();
        if source.trim().is_empty() {
            return;
        }
        let alt = self.alt_input.read(cx).value().to_string();
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            commit_image(
                document_view,
                &source,
                &alt,
                self.edit_target.as_ref(),
                document_context,
            );
        });
        window.focus(&document_focus, cx);
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            document_view
                .remove_overlay(&OverlayId::new(IMAGE_PICKER_OVERLAY_ID), document_context);
        });
        window.focus(&document_focus, cx);
    }

    fn render_preview(&self, ui: &UiTheme, muted: gpui_kit::Hsla) -> Option<AnyElement> {
        match &self.preview {
            ImagePreviewState::Idle => None,
            ImagePreviewState::Loading => Some(
                div()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(ui.control_radius))
                    .bg(ui.card_background)
                    .text_size(px(ui.text_xs))
                    .text_color(muted)
                    .child("Loading…")
                    .into_any_element(),
            ),
            ImagePreviewState::Error => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(ui.control_radius))
                    .bg(ui.danger_background)
                    .text_size(px(ui.text_xs))
                    .text_color(ui.danger_foreground)
                    .child(Icon::new(IconName::TriangleAlert).xsmall())
                    .child("Preview unavailable")
                    .into_any_element(),
            ),
            ImagePreviewState::Ready {
                source,
                image,
                width_px,
                height_px,
            } => {
                let (display_width, display_height) = fit_preview_dimensions(*width_px, *height_px);
                let paint_image = Arc::clone(image);
                let thumb = canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, (), window, _cx| {
                        if let Err(error) = window.paint_image(
                            bounds,
                            bounds,
                            Corners::all(px(4.0)),
                            Arc::clone(&paint_image),
                            0,
                            false,
                        ) {
                            eprintln!("richmark: failed to paint image preview: {error}");
                        }
                    },
                )
                .w(px(display_width))
                .h(px(display_height));

                let mut caption = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .text_size(px(ui.text_xs))
                    .text_color(muted)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(source.clone()),
                    );
                if *width_px > 0 && *height_px > 0 {
                    caption = caption.child(
                        div()
                            .flex_shrink_0()
                            .child(format!("{width_px} × {height_px}")),
                    );
                }

                Some(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.0))
                        .p(px(8.0))
                        .rounded(px(ui.control_radius))
                        .bg(ui.card_background)
                        .child(thumb)
                        .child(caption)
                        .into_any_element(),
                )
            }
        }
    }
}

fn fit_preview_dimensions(width_px: u32, height_px: u32) -> (f32, f32) {
    let raw_w = (width_px as f32).max(1.0);
    let raw_h = (height_px as f32).max(1.0);
    let scale = (PREVIEW_MAX_WIDTH_PX / raw_w)
        .min(PREVIEW_MAX_HEIGHT_PX / raw_h)
        .min(1.0);
    ((raw_w * scale).max(24.0), (raw_h * scale).max(24.0))
}

impl Focusable for ImagePickerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ImagePickerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base_theme = BaseTheme::global(cx);
        let theme = RichTheme::from_gpui_theme(&base_theme);
        let ui = &theme.ui;
        let muted = base_theme.tokens.colors.muted_foreground;
        let source_value = self.source_input.read(cx).value();
        let can_submit = !source_value.trim().is_empty();
        let candidates = self.path_candidates(window, cx);
        let selected = if candidates.is_empty() {
            0
        } else {
            self.selected_index.min(candidates.len() - 1)
        };

        let source_row = div().flex().items_center().gap(px(6.0)).child(
            div()
                .flex_1()
                .min_w_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(&self.source_input).small()),
        );

        #[cfg(not(target_family = "wasm"))]
        let source_row = source_row.child(
            Button::new("richmark-image-browse")
                .outline()
                .small()
                .icon(IconName::FolderOpen)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.browse_local_image(window, cx);
                })),
        );

        let mut body_children: Vec<AnyElement> = vec![source_row.into_any_element()];

        if !candidates.is_empty() {
            let rows: Vec<AnyElement> = candidates
                .into_iter()
                .enumerate()
                .map(|(index, candidate)| {
                    let is_selected = index == selected;
                    let icon = if candidate.is_directory {
                        IconName::FolderOpen
                    } else {
                        IconName::Image
                    };
                    let label = candidate.display_name.clone();
                    let picked = candidate;
                    render_autocomplete_row(
                        ("richmark-image-ac", index),
                        AutocompletePrefix::Icon(icon),
                        label,
                        is_selected,
                        ui,
                        muted,
                        cx.listener(move |this, _, window, cx| {
                            this.apply_candidate(&picked, window, cx);
                        }),
                    )
                })
                .collect();
            body_children.push(render_autocomplete_list(rows, ui).into_any_element());
        } else if let Some(preview_element) = self.render_preview(ui, muted) {
            body_children.push(preview_element);
        }

        body_children.push(
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(&self.alt_input).small())
                .into_any_element(),
        );

        let is_edit = self.edit_target.is_some();
        let footer_action = Button::new("richmark-image-insert")
            .primary()
            .xsmall()
            .disabled(!can_submit)
            .label(if is_edit { "Save" } else { "Insert" })
            .on_click(cx.listener(|this, _, window, cx| {
                this.confirm(window, cx);
            }))
            .into_any_element();

        render_picker_shell(
            "richmark-image-picker",
            &self.focus_handle,
            if is_edit {
                "Edit Image"
            } else {
                "Insert Image"
            },
            ui,
            body_children,
            footer_action,
            cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        this.dismiss(window, cx);
                    }
                    "tab" => {
                        cx.stop_propagation();
                        this.handle_tab(window, cx);
                    }
                    "up" => {
                        cx.stop_propagation();
                        this.move_selection(-1, window, cx);
                    }
                    "down" => {
                        cx.stop_propagation();
                        this.move_selection(1, window, cx);
                    }
                    _ => {}
                }
            }),
        )
    }
}
