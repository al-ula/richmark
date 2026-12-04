//! Focused source-backed Markdown editor example.
//!
//! Demonstrates lossless byte preservation with `SourceBuffer`, rich block projection via
//! `MarkdownSourcePresentation`, and live syntax reveal toggling.
//!
//! Run with: `cargo run -p richmark --example markdown_source`

use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, Styled, Subscription, Window, WindowBounds,
    WindowOptions, div, px, size,
};
use gpui_rich::model::source::SourceBuffer;
use gpui_rich::prelude::*;
use richmark::markdown::codec::MarkdownSourcePresentation;

const INITIAL_MARKDOWN: &str = "\
# Source-Backed Markdown\r\n\n\
Edits preserve **every unedited byte**, including *emphasis*,\n\
`inline code`, and line endings.  \n\
Shift+Enter inserts a visible line break without starting a paragraph.\n\n\
```rust\n\
fn main() {\n\
    println!(\"Projected code block\");\n\
}\n\
```\n\n\
| Mode | Description |\n\
| --- | --- |\n\
| Projected | Renders headings, tables, and code blocks richly |\n\
| Raw Syntax | Reveals exact Markdown syntax across the entire buffer |\n\n\
Click a projected block to edit its Markdown source, or click **Show Syntax** above.\n";

struct MarkdownSourceApp {
    document_view: Entity<RichDocumentView>,
    _event_subscription: Subscription,
    revision: u64,
}

impl MarkdownSourceApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut policy = InteractionPolicy::editable();
        policy.editing.input_rules = true;

        let document_view = cx.new(|cx| {
            let mut view =
                RichDocumentView::new_source(SourceBuffer::new(INITIAL_MARKDOWN.into()), cx);
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default().with_paragraph_mode(true),
                )),
                cx,
            );
            view.configure(
                ViewConfigPatch::new()
                    .with_policy(ConfigChange::Set(policy))
                    .with_theme(ConfigChange::Set(ThemeSource::FollowApp)),
                cx,
            );
            view
        });

        let event_subscription = cx.subscribe(
            &document_view,
            |this, _view, event: &RichDocumentEvent, cx| {
                if let RichDocumentEvent::SourceEdited { change } = event {
                    this.revision = change.revision;
                    cx.notify();
                }
            },
        );

        Self {
            document_view,
            _event_subscription: event_subscription,
            revision: 0,
        }
    }
}

impl Render for MarkdownSourceApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.document_view.read(cx).active_theme(cx);
        let revealed = self
            .document_view
            .read(cx)
            .source_syntax_revealed()
            .unwrap_or(false);
        let button_bg = if revealed {
            theme.ui.control_active_background
        } else {
            theme.ui.control_background
        };
        let button_hover = if revealed {
            theme.ui.control_active_background
        } else {
            theme.ui.control_hover_background
        };
        let button_border = if revealed {
            theme.ui.control_active_border
        } else {
            theme.ui.control_border
        };
        let button_fg = if revealed {
            theme.ui.control_active_foreground
        } else {
            theme.canvas.text
        };

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(8.0))
            .bg(theme.canvas.surface_background)
            .border_b_1()
            .border_color(theme.ui.separator)
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.canvas.text)
                    .child("Markdown Source"),
            )
            .child(
                div()
                    .id("toggle-syntax")
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(theme.ui.control_radius))
                    .bg(button_bg)
                    .border_1()
                    .border_color(button_border)
                    .hover(move |style| style.bg(button_hover))
                    .text_size(px(theme.ui.text_sm))
                    .text_color(button_fg)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.document_view.update(cx, |view, cx| {
                                if let Some(current) = view.source_syntax_revealed() {
                                    view.reveal_source(!current, cx);
                                }
                            });
                            cx.notify();
                        }),
                    )
                    .child(if revealed {
                        "Hide Syntax"
                    } else {
                        "Show Syntax"
                    }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(theme.ui.text_xs))
                    .text_color(theme.canvas.muted_text)
                    .child(SharedString::from(format!("Revision {}", self.revision))),
            );

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.canvas.surface_background)
            .font_family(theme.ui.font_family.clone())
            .child(header)
            .child(
                gpui_kit::base::FocusableExt::focus_ring(
                    RichEditor::new(&self.document_view),
                    false,
                )
                .flex_1()
                .size_full(),
            )
    }
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        register_default_keybindings(cx);

        let bounds = Bounds::centered(None, size(px(940.0), px(700.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        if let Err(error) =
            gpui_kit::open_window(options, cx, |_window, cx| cx.new(MarkdownSourceApp::new))
        {
            eprintln!("markdown_source: failed to open window: {error}");
        }
    });
}
