//! Embedded live-syncing YAML/TOML source editor for expanded frontmatter cards.

use super::extension::{SetFrontmatterCardState, UpdateFrontmatterSource};
use super::{FrontmatterCardView, FrontmatterFormat};
use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Render, Styled as _, Subscription, WeakEntity,
    Window, div,
};
use gpui_rich::gpui::extensions::syntax::SyntaxHighlightExtension;
use gpui_rich::gpui::theme::RichTheme;
use gpui_rich::gpui::view::{
    ConfigChange, RichDocumentEvent, RichDocumentView, ThemeSource, ViewConfigPatch,
};
use gpui_rich::model::block::BlockId;
use gpui_rich::model::command::{InteractionPolicy, RichCommand};
use gpui_rich::model::extensions::syntax::SetSourceLanguageCommand;
use gpui_rich::model::source::SourceBuffer;
use gpui_rich::model::style::{
    Edges, HorizontalLayout, InlineStyle, LineHeight, NamedStyle, StyleId, StyleSheet,
};
use std::rc::Rc;

const EDITOR_FONT_SIZE_PT: f32 = 9.5;
const EDITOR_LINE_HEIGHT_MULT: f32 = 1.45;
const EDITOR_MARGINS_PT: Edges = Edges::new(6.0, 10.0, 8.0, 10.0);

fn plain_source_policy(editable: bool) -> InteractionPolicy {
    if editable {
        let mut policy = InteractionPolicy::editable();
        policy.editing.formatting.enabled = false;
        policy.editing.tables.enabled = false;
        policy.editing.rich_paste = false;
        policy.editing.input_rules = false;
        policy.reading.heading_collapse = false;
        policy.reading.code_copy = false;
        policy
    } else {
        let mut policy = InteractionPolicy::viewer();
        policy.reading.heading_collapse = false;
        policy.reading.code_copy = false;
        policy
    }
}

fn editor_theme(theme: &RichTheme) -> RichTheme {
    let mut resolved = theme.clone();
    resolved.canvas.surface_background = theme.ui.input_background;
    resolved
}

fn editor_style_override(mono_font_family: &str) -> StyleSheet {
    StyleSheet::empty().with_style(NamedStyle {
        id: StyleId::NORMAL,
        name: "FrontmatterSource".into(),
        text: InlineStyle::default()
            .with_font_family(mono_font_family)
            .with_font_size(EDITOR_FONT_SIZE_PT),
        space_before_pt: 0.0,
        space_after_pt: 0.0,
        line_height: LineHeight::Multiplier(EDITOR_LINE_HEIGHT_MULT),
        align: None,
    })
}

/// Live-syncing monospace YAML/TOML source editor embedded inside a frontmatter card.
pub(super) struct FrontmatterSourceEditor {
    block_id: BlockId,
    format: FrontmatterFormat,
    parent_view: WeakEntity<RichDocumentView>,
    editor_view: Entity<RichDocumentView>,
    editable: bool,
    theme: RichTheme,
    zoom: f32,
    last_synced_source: String,
    syncing_from_parent: bool,
    _mutation_subscription: Subscription,
}

impl FrontmatterSourceEditor {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        block_id: BlockId,
        format: FrontmatterFormat,
        source: &str,
        theme: &RichTheme,
        editable: bool,
        zoom: f32,
        parent_view: WeakEntity<RichDocumentView>,
        cx: &mut Context<Self>,
    ) -> Self {
        let policy = plain_source_policy(editable);
        let resolved_theme = editor_theme(theme);
        let style_override = editor_style_override(theme.ui.mono_font_family.as_ref());
        let editor_view = cx.new(|view_context| {
            let mut view =
                RichDocumentView::new_source(SourceBuffer::new(source.to_owned()), view_context);
            view.reveal_source(true, view_context);
            view.configure(
                ViewConfigPatch::new()
                    .with_policy(ConfigChange::Set(policy))
                    .with_theme(ConfigChange::Set(ThemeSource::Explicit(Box::new(
                        resolved_theme,
                    ))))
                    .with_style_override(ConfigChange::Set(style_override)),
                view_context,
            );
            view.dispatch_programmatic_command(
                RichCommand::SetHorizontalLayout(HorizontalLayout::Fill),
                view_context,
            );
            view.dispatch_programmatic_command(
                RichCommand::SetMargins(EDITOR_MARGINS_PT),
                view_context,
            );
            view.dispatch_programmatic_command(RichCommand::SetZoom(zoom), view_context);
            let syntax =
                SyntaxHighlightExtension::syntect().with_source_language(format.syntax_language());
            if let Err(error) = view.install_syntax_highlighting_with(syntax, view_context) {
                #[cfg(target_family = "wasm")]
                log::warn!("richmark: frontmatter syntax highlight setup failed: {error}");
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: frontmatter syntax highlight setup failed: {error}");
            }
            view.set_theme_customizer(
                Some(Rc::new(crate::app::syntax_theme::apply_app_syntax_theme)),
                view_context,
            );
            view
        });

        let mutation_subscription = cx.subscribe(
            &editor_view,
            |this, _editor, event: &RichDocumentEvent, cx| {
                if this.syncing_from_parent || !this.editable {
                    return;
                }
                if matches!(
                    event,
                    RichDocumentEvent::SourceEdited { .. }
                        | RichDocumentEvent::DocumentMutated { .. }
                ) {
                    this.sync_to_parent(cx);
                }
            },
        );

        Self {
            block_id,
            format,
            parent_view,
            editor_view,
            editable,
            theme: theme.clone(),
            zoom,
            last_synced_source: source.to_owned(),
            syncing_from_parent: false,
            _mutation_subscription: mutation_subscription,
        }
    }

    pub(super) fn sync(
        &mut self,
        format: FrontmatterFormat,
        source: &str,
        theme: &RichTheme,
        editable: bool,
        zoom: f32,
        cx: &mut Context<Self>,
    ) {
        let format_changed = self.format != format;
        let source_changed = self.last_synced_source != source;
        let theme_changed = self.theme != *theme;
        let mono_font_changed = self.theme.ui.mono_font_family != theme.ui.mono_font_family;
        let editable_changed = self.editable != editable;
        let zoom_changed = (self.zoom - zoom).abs() > 0.001;

        if !format_changed
            && !source_changed
            && !theme_changed
            && !editable_changed
            && !zoom_changed
        {
            return;
        }

        self.format = format;
        self.theme = theme.clone();
        self.editable = editable;
        self.zoom = zoom;

        if source_changed {
            self.syncing_from_parent = true;
            self.last_synced_source = source.to_owned();
            let replacement = SourceBuffer::new(source.to_owned());
            self.editor_view.update(cx, |view, view_context| {
                view.set_source_buffer(replacement, view_context);
            });
            self.syncing_from_parent = false;
        }

        if format_changed {
            self.editor_view.update(cx, |view, view_context| {
                view.dispatch_extension_command(
                    SetSourceLanguageCommand(Some(format.syntax_language().to_owned())),
                    view_context,
                );
            });
        }

        if theme_changed || editable_changed || zoom_changed || mono_font_changed {
            let next_theme = editor_theme(theme);
            let next_style = mono_font_changed
                .then(|| editor_style_override(theme.ui.mono_font_family.as_ref()));
            self.editor_view.update(cx, |view, view_context| {
                let mut patch = ViewConfigPatch::new();
                if theme_changed {
                    patch = patch.with_theme(ConfigChange::Set(ThemeSource::Explicit(Box::new(
                        next_theme,
                    ))));
                }
                if editable_changed {
                    patch = patch.with_policy(ConfigChange::Set(plain_source_policy(editable)));
                }
                if let Some(style) = next_style {
                    patch = patch.with_style_override(ConfigChange::Set(style));
                }
                view.configure(patch, view_context);
                if zoom_changed {
                    view.dispatch_programmatic_command(RichCommand::SetZoom(zoom), view_context);
                }
            });
        }

        cx.notify();
    }

    pub(super) fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus_handle = self.editor_view.read(cx).focus_handle(cx);
        window.focus(&focus_handle, cx);
    }

    fn sync_to_parent(&mut self, cx: &mut Context<Self>) {
        let Some(next_source) = self
            .editor_view
            .read(cx)
            .source_buffer()
            .map(|buffer| buffer.text().to_owned())
        else {
            return;
        };
        if next_source == self.last_synced_source {
            return;
        }
        self.last_synced_source = next_source.clone();
        let block_id = self.block_id;
        if let Some(parent) = self.parent_view.upgrade() {
            parent.update(cx, |view, view_context| {
                view.dispatch_extension_command(
                    UpdateFrontmatterSource {
                        block_id,
                        source: next_source,
                    },
                    view_context,
                );
            });
        }
    }
}

impl Render for FrontmatterSourceEditor {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let block_id = self.block_id;
        let parent_view = self.parent_view.clone();

        div()
            .size_full()
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if let Some(parent) = parent_view.upgrade() {
                        parent.update(cx, |view, view_context| {
                            view.dispatch_extension_command(
                                SetFrontmatterCardState {
                                    block_id,
                                    collapsed: None,
                                    view: Some(FrontmatterCardView::Fields),
                                },
                                view_context,
                            );
                            let handle = view.focus_handle(view_context);
                            window.focus(&handle, view_context);
                        });
                    }
                    cx.stop_propagation();
                }
            })
            .child(self.editor_view.clone())
    }
}
