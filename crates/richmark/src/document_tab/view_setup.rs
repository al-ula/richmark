//! Editor view extension setup for newly created document tabs.

use crate::book::BookIndexHandle;
use crate::flowchart::FlowchartBackend;
use crate::frontmatter::FrontmatterExtension;
use crate::pickers::footnote::FootnotePickerExtension;
use crate::pickers::media::MediaPickerExtension;
use crate::pickers::table::TablePickerExtension;
use crate::pickers::wikilink::WikilinkExtension;
use crate::slash_commands::RichmarkSlashExtension;
use crate::storage::DocumentLocation;
use gpui_kit::Context;
use gpui_rich::gpui::{
    extension::ExtensionRegistrationError,
    extensions::{mermaid::MermaidExtension, syntax::SyntaxHighlightExtension},
    view::RichDocumentView,
};
use std::cell::RefCell;
use std::rc::Rc;

fn log_registration_error(feature: &str, error: &ExtensionRegistrationError) {
    #[cfg(target_family = "wasm")]
    log::error!("richmark: failed to register {feature}: {error}");
    #[cfg(not(target_family = "wasm"))]
    eprintln!("richmark: failed to register {feature}: {error}");
}

pub(crate) fn configure_document_view(
    view: &mut RichDocumentView,
    source_language: &str,
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    book_index: BookIndexHandle,
    view_context: &mut Context<RichDocumentView>,
) {
    if let Err(error) = view.install_emoji(view_context) {
        log_registration_error("emoji extension", &error);
    }
    if let Err(error) = view.install_equation(view_context) {
        log_registration_error("equation extension", &error);
    }
    let mermaid = MermaidExtension::builtin().with_flowchart_backend(FlowchartBackend);
    if let Err(error) = view.install_mermaid_with(mermaid, view_context) {
        log_registration_error("mermaid extension", &error);
    }
    if let Err(error) = view.install_extension(FrontmatterExtension::new(), view_context) {
        log_registration_error("frontmatter extension", &error);
    }
    if let Err(error) = view.install_extension(TablePickerExtension::new(), view_context) {
        log_registration_error("table picker extension", &error);
    }
    if let Err(error) = view.install_extension(FootnotePickerExtension::new(), view_context) {
        log_registration_error("footnote picker extension", &error);
    }
    if let Err(error) = view.install_extension(
        MediaPickerExtension::with_context(Rc::clone(&document_location), book_index.clone()),
        view_context,
    ) {
        log_registration_error("media picker extension", &error);
    }
    if let Err(error) = view.install_extension(
        WikilinkExtension::new(document_location, book_index),
        view_context,
    ) {
        log_registration_error("wikilink extension", &error);
    }
    view.set_selection_toolbar_link_handler(Some(Rc::new(|document_view, cx| {
        document_view.dispatch_extension_command(crate::pickers::media::OpenLinkPicker, cx);
    })));
    if let Err(error) = view.install_extension(RichmarkSlashExtension::new(), view_context) {
        log_registration_error("slash command extension", &error);
    }
    let syntax = SyntaxHighlightExtension::syntect().with_source_language(source_language);
    if let Err(error) = view.install_syntax_highlighting_with(syntax, view_context) {
        log_registration_error("syntax highlighting extension", &error);
    }
    view.set_theme_customizer(
        Some(Rc::new(crate::app::syntax_theme::apply_app_syntax_theme)),
        view_context,
    );
}
