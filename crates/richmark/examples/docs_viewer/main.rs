//! Interactive showcase application for the non-paginated `gpui-rich` engine.
//!
//! Shared between the Richmark desktop example and the WebAssembly showcase crate.

mod chrome;
mod completions;
mod documents;
mod extensions;
mod units;

use chrome::{
    render_font_menu, render_format_bar, render_header_bar, render_margin_menu,
    sync_selection_bubble_overlay,
};
use completions::{
    DocsMentionCompletionProvider, DocsSlashCompletionProvider, RustCodeCompletionProvider,
};
use documents::{
    DocumentPreset, build_blank_document, build_markdown_source_buffer, build_showcase_document,
    register_sample_assets,
};
use extensions::{CalloutBlockRenderer, StatusBadgeRenderer};
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div,
};
use gpui_rich::gpui::asset::MemoryAssetProvider;
use gpui_rich::gpui::view::ViewState;
use gpui_rich::layout::block::BlockChromeMetrics;
use gpui_rich::model::style::{Edges, PaperSpec};
use gpui_rich::prelude::*;
use richmark::markdown::codec::MarkdownSourcePresentation;
use units::DisplayUnit;

pub struct DocsViewerApp {
    pub(crate) document_view: Entity<RichDocumentView>,
    _event_subscription: Subscription,
    pub(crate) active_preset: DocumentPreset,
    pub(crate) last_paper_spec: PaperSpec,
    pub(crate) display_unit: DisplayUnit,
    pub(crate) dark_mode: bool,
    pub(crate) font_menu_open: bool,
    pub(crate) font_menu_top: f32,
    pub(crate) margin_menu_open: bool,
    pub(crate) margin_menu_anchor: (f32, f32),
    pub(crate) available_fonts: Vec<SharedString>,
    pub(crate) status_message: SharedString,
}

impl DocsViewerApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let assets = MemoryAssetProvider::new();
        register_sample_assets(&assets);
        let document = build_showcase_document();

        let document_view = cx.new(|cx| {
            let mut chrome_metrics = BlockChromeMetrics::default();
            chrome_metrics.code_line_number_gutter_pt = 28.0;
            let mut view = RichDocumentView::new_with_config(
                document,
                ViewConfig::default()
                    .with_chrome_metrics(chrome_metrics)
                    .with_emit_hover_events(true),
                cx,
            )
            .with_asset_provider(assets);
            let syntax = gpui_rich::gpui::extensions::syntax::SyntaxHighlightExtension::syntect()
                .with_source_language("markdown");
            if let Err(error) = view.install_syntax_highlighting_with(syntax, cx) {
                eprintln!("docs_viewer: failed to install syntax highlighting: {error}");
            }
            richmark::markdown::input::register_markdown_input_rules(&mut view);
            if let Err(error) = view.register_block_renderer(CalloutBlockRenderer, cx) {
                eprintln!("docs_viewer: failed to register callout renderer: {error}");
            }
            if let Err(error) = view.register_inline_renderer(StatusBadgeRenderer, cx) {
                eprintln!("docs_viewer: failed to register status renderer: {error}");
            }
            if let Err(error) = view.install_mermaid(cx) {
                eprintln!("docs_viewer: failed to install mermaid extension: {error}");
            }
            if let Err(error) = view.install_equation(cx) {
                eprintln!("docs_viewer: failed to install equation extension: {error}");
            }
            if let Err(error) = view.install_emoji(cx) {
                eprintln!("docs_viewer: failed to install emoji extension: {error}");
            }
            if let Err(error) =
                view.register_completion_provider(DocsSlashCompletionProvider::new())
            {
                eprintln!("docs_viewer: failed to register slash completions: {error}");
            }
            if let Err(error) =
                view.register_completion_provider(DocsMentionCompletionProvider::new())
            {
                eprintln!("docs_viewer: failed to register mention completions: {error}");
            }
            if let Err(error) = view.register_completion_provider(RustCodeCompletionProvider::new())
            {
                eprintln!("docs_viewer: failed to register rust completions: {error}");
            }
            view
        });

        let event_subscription = cx.subscribe(
            &document_view,
            |this, view, event: &RichDocumentEvent, cx| match event {
                RichDocumentEvent::LinkActivated { href } => {
                    this.status_message = format!("Link: {href}").into();
                    cx.notify();
                }
                RichDocumentEvent::SmartChipActivated { label, .. } => {
                    this.status_message = format!("Chip: {label}").into();
                    cx.notify();
                }
                RichDocumentEvent::CodeBlockCopied { .. } => {
                    this.status_message = SharedString::from("Code block copied");
                    cx.notify();
                }
                RichDocumentEvent::CodeBlockLanguageRequested { .. } => {
                    this.status_message = SharedString::from("Code language requested");
                    cx.notify();
                }
                RichDocumentEvent::DocumentMutated { change_set } => {
                    this.status_message =
                        format!("Mutated {} block(s)", change_set.dirty_blocks.len()).into();
                    cx.notify();
                }
                RichDocumentEvent::SourceEdited { change } => {
                    this.status_message = format!("Source revision {}", change.revision).into();
                    cx.notify();
                }
                RichDocumentEvent::SelectionChanged { .. } => {
                    view.update(cx, |document_view, cx| {
                        sync_selection_bubble_overlay(document_view, cx);
                    });
                    cx.notify();
                }
                RichDocumentEvent::ContextMenuRequested { target, .. } => {
                    this.status_message = if target.is_some() {
                        "Context menu: document target".into()
                    } else {
                        "Context menu: canvas".into()
                    };
                    cx.notify();
                }
                RichDocumentEvent::FilesDropped { paths, .. } => {
                    this.status_message = format!("Dropped {} file(s)", paths.len()).into();
                    cx.notify();
                }
                RichDocumentEvent::ViewportChanged { .. } => cx.notify(),
                RichDocumentEvent::CommandExecuted { .. } => {}
                _ => {}
            },
        );

        Self {
            document_view,
            _event_subscription: event_subscription,
            active_preset: DocumentPreset::RichShowcase,
            last_paper_spec: PaperSpec::LETTER,
            display_unit: DisplayUnit::Pt,
            dark_mode: false,
            font_menu_open: false,
            font_menu_top: 120.0,
            margin_menu_open: false,
            margin_menu_anchor: (360.0, 46.0),
            available_fonts: Vec::new(),
            status_message: SharedString::from("Viewer"),
        }
    }

    pub(crate) fn editable_policy() -> InteractionPolicy {
        let mut policy = InteractionPolicy::editable();
        policy.editing.input_rules = true;
        policy
    }

    pub(crate) fn edges_approx_eq(left: Edges, right: Edges) -> bool {
        (left.top - right.top).abs() < 0.5
            && (left.right - right.right).abs() < 0.5
            && (left.bottom - right.bottom).abs() < 0.5
            && (left.left - right.left).abs() < 0.5
    }

    pub(crate) fn margin_preset_label(margins: Edges) -> &'static str {
        if Self::edges_approx_eq(margins, Edges::MARGINS_NARROW) {
            "Narrow"
        } else if Self::edges_approx_eq(margins, Edges::MARGINS_MODERATE) {
            "Moderate"
        } else if Self::edges_approx_eq(margins, Edges::MARGINS_NORMAL) {
            "Normal"
        } else if Self::edges_approx_eq(margins, Edges::MARGINS_WIDE) {
            "Wide"
        } else {
            "Custom"
        }
    }

    pub(crate) fn dispatch_command(&mut self, command: RichCommand, cx: &mut Context<Self>) {
        self.document_view.update(cx, |view, cx| {
            view.dispatch_command(command, cx);
        });
    }

    pub(crate) fn set_policy(
        &mut self,
        policy: InteractionPolicy,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.status_message = SharedString::from(label);
        self.document_view.update(cx, |view, cx| {
            view.configure(
                ViewConfigPatch::new().with_policy(ConfigChange::Set(policy)),
                cx,
            );
            sync_selection_bubble_overlay(view, cx);
        });
        cx.notify();
    }

    pub(crate) fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        let next_theme = if self.dark_mode {
            RichTheme::dark()
        } else {
            RichTheme::light()
        };
        self.document_view.update(cx, |view, cx| {
            view.configure(
                ViewConfigPatch::new().with_theme(ConfigChange::Set(ThemeSource::Explicit(
                    Box::new(next_theme),
                ))),
                cx,
            );
        });
        cx.notify();
    }

    pub(crate) fn apply_margins(&mut self, next_margins: Edges, cx: &mut Context<Self>) {
        let clamped = next_margins.clamped_non_negative();
        if matches!(
            self.document_view
                .read(cx)
                .document()
                .config
                .horizontal_layout,
            HorizontalLayout::Paper(_)
        ) {
            self.last_paper_spec.margins_pt = clamped;
        }
        self.dispatch_command(RichCommand::SetMargins(clamped), cx);
        cx.notify();
    }

    pub(crate) fn switch_preset(&mut self, preset: DocumentPreset, cx: &mut Context<Self>) {
        self.active_preset = preset;
        self.font_menu_open = false;
        self.margin_menu_open = false;

        let current_config = self.document_view.read(cx).document().config.clone();
        match preset {
            DocumentPreset::RichShowcase => {
                let mut document = build_showcase_document();
                document.config = current_config;
                self.document_view.update(cx, |view, cx| {
                    view.replace_document(document, cx);
                    sync_selection_bubble_overlay(view, cx);
                });
                self.status_message = SharedString::from("Rich Showcase");
            }
            DocumentPreset::MarkdownSource => {
                let source = build_markdown_source_buffer();
                self.document_view.update(cx, |view, cx| {
                    view.set_source_buffer(source, cx);
                    view.set_source_presentation(
                        Some(Box::new(MarkdownSourcePresentation::default())),
                        cx,
                    );
                    view.configure(
                        ViewConfigPatch::new()
                            .with_policy(ConfigChange::Set(Self::editable_policy())),
                        cx,
                    );
                    sync_selection_bubble_overlay(view, cx);
                });
                self.status_message = SharedString::from("Markdown Source");
            }
            DocumentPreset::Blank => {
                let mut document = build_blank_document();
                document.config = current_config;
                self.document_view.update(cx, |view, cx| {
                    view.replace_document(document, cx);
                    view.configure(
                        ViewConfigPatch::new()
                            .with_policy(ConfigChange::Set(Self::editable_policy())),
                        cx,
                    );
                    sync_selection_bubble_overlay(view, cx);
                });
                self.status_message = SharedString::from("Blank Document");
            }
        }
        cx.notify();
    }

    fn ensure_fonts_loaded(&mut self, window: &Window) {
        if !self.available_fonts.is_empty() {
            return;
        }
        let mut names: Vec<String> = window
            .text_system()
            .all_font_names()
            .into_iter()
            .filter(|name| !name.starts_with('.'))
            .collect();
        names.sort_by_key(|name| name.to_ascii_lowercase());
        names.dedup();
        self.available_fonts = names.into_iter().map(SharedString::from).collect();
    }
}

impl Render for DocsViewerApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_fonts_loaded(window);
        let theme = self.document_view.read(cx).active_theme(cx);
        let view_state = self.document_view.read(cx).query(ViewState);
        let policy = view_state.policy;
        let active_margins = view_state.margins_pt;

        if !policy.editing.enabled {
            self.font_menu_open = false;
        }

        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.canvas.surface_background)
            .font_family(theme.ui.font_family.clone())
            .child(render_header_bar(self, &theme, cx));

        let mut active_font_selection = None;
        if policy.editing.enabled {
            let (format_bar, font_selection) = render_format_bar(self, &theme, cx);
            active_font_selection = font_selection;
            root = root.child(format_bar);
        }

        root = root.child(
            gpui_kit::base::FocusableExt::focus_ring(RichEditor::new(&self.document_view), false)
                .flex_1()
                .size_full(),
        );

        if self.font_menu_open && policy.editing.enabled {
            root = root.child(render_font_menu(
                self,
                &active_font_selection,
                &theme,
                window,
                cx,
            ));
        }

        if self.margin_menu_open {
            root = root.child(render_margin_menu(self, active_margins, &theme, window, cx));
        }

        root
    }
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    use gpui_kit::{App, Bounds, WindowBounds, WindowOptions, px, size};

    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        register_default_keybindings(cx);
        let bounds = Bounds::centered(None, size(px(1160.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        if let Err(error) =
            gpui_kit::open_window(options, cx, |_window, cx| cx.new(DocsViewerApp::new))
        {
            eprintln!("docs_viewer: failed to open window: {error}");
        }
    });
}
