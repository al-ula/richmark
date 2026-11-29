//! Minimal editable `gpui-rich` example.
//!
//! Run with: `cargo run --example minimal_editor`

use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, Render, Styled, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use gpui_rich::model::style::StyleId;
use gpui_rich::prelude::*;

struct MinimalEditorApp {
    document_view: Entity<RichDocumentView>,
}

impl MinimalEditorApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut document = Document::new();
        document.add_paragraph(
            InlineContent::plain("Minimal Rich Editor"),
            BlockStyle::named(StyleId::TITLE),
        );
        document.add_paragraph(
            InlineContent::plain(
                "Click anywhere to start typing. Markdown input rules (such as # headings, **bold**, and - lists) are enabled.",
            ),
            BlockStyle::default(),
        );

        let mut policy = InteractionPolicy::editable();
        policy.editing.input_rules = true;

        let document_view = cx.new(|cx| {
            let mut view = RichDocumentView::new_with_config(
                document,
                ViewConfig::default()
                    .with_policy(policy)
                    .with_theme(ThemeSource::FollowApp),
                cx,
            );
            view.register_markdown_input_rules();
            view
        });

        Self { document_view }
    }
}

impl Render for MinimalEditorApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.document_view.read(cx).active_theme(cx);
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.canvas.surface_background)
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

        let bounds = Bounds::centered(None, size(px(900.0), px(680.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        if let Err(error) =
            gpui_kit::open_window(options, cx, |_window, cx| cx.new(MinimalEditorApp::new))
        {
            eprintln!("minimal_editor: failed to open window: {error}");
        }
    });
}
