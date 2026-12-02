//! A rich text document viewer and editor for GPUI applications.
//!
//! `gpui-rich` renders and edits rich documents inside `gpui_kit` views, supporting formatted
//! text, headings, lists, tables, callouts, code blocks, images, and custom block or inline
//! extensions. Documents can be built programmatically or converted through pluggable codecs,
//! and displayed in either a full-width canvas or a centered paper sheet.
//!
//! # Quick Start
//!
//! Register the default keybindings once at application startup, construct a
//! `RichDocumentView` for your [`model::block::Document`], and render it with `RichEditor`:
//!
//! ```rust,no_run
//! # #[cfg(feature = "gpui")]
//! # fn example(cx: &mut gpui_kit::App) {
//! use gpui_kit::{AppContext, Context, Entity, IntoElement, Render, Styled, Window};
//! use gpui_rich::prelude::*;
//!
//! register_default_keybindings(cx);
//!
//! struct EditorPane {
//!     view: Entity<RichDocumentView>,
//! }
//!
//! impl EditorPane {
//!     fn new(cx: &mut Context<Self>) -> Self {
//!         let mut document = Document::new();
//!         document.add_paragraph(
//!             InlineContent::plain("Hello, gpui-rich!"),
//!             BlockStyle::default(),
//!         );
//!
//!         let config = ViewConfig::default()
//!             .with_policy(InteractionPolicy::editable())
//!             .with_theme(ThemeSource::FollowApp);
//!
//!         let view = cx.new(|cx| RichDocumentView::new_with_config(document, config, cx));
//!         Self { view }
//!     }
//! }
//!
//! impl Render for EditorPane {
//!     fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
//!         RichEditor::new(&self.view).size_full()
//!     }
//! }
//! # }
//! ```
//!
//! # Where to Start
//!
//! * **Embed a viewer or editor**: Import common types from [`prelude`], then configure
//!   `RichDocumentView` with `ViewConfig`, `InteractionPolicy`, and `RichCommand`.
//! * **Create, mutate, or convert documents**: Use [`model`] for [`model::block::Document`],
//!   [`model::codec::DocumentCodec`], transactions, and queries.
//! * **Run headless layout or custom text shaping**: Use [`layout`] ([`layout::flow::FlowLayout`],
//!   [`layout::shaper::TextShaper`]). Both [`model`] and [`layout`] compile with
//!   `--no-default-features` and have zero GPUI dependencies.
//! * **Theme and extend the editor**: Use the `gpui` module for `RichTheme`, anchored overlays,
//!   caret completions, and custom block or inline renderers.
//!
//! # Host Application Boundary
//!
//! `gpui-rich` owns document state transitions, layout, rendering, IME preedit, and GPUI actions
//! scoped to the `"RichDocument"` key context. Consuming host applications own outer chrome
//! (toolbars, menus, find bar UI, outline sidebars, command palettes), keymap customization,
//! asset fetching via `gpui::asset::AssetProvider`, and file workflows.
//! Source-preserving editing delegates language syntax and source transformations to the host's
//! [`model::source::SourcePresentation`].
//!
//! Policy gating via [`model::command::InteractionPolicy`] controls user interactions independently
//! of rendering and codecs. Programmatic dispatch bypasses user policy for trusted host
//! operations, while user-initiated dispatch honors active reading and editing policy flags.
//!
//! # Extensibility
//!
//! 1. **Theming and Host Events**: `gpui::theme::RichTheme` organizes visual tokens across
//!    `canvas`, `paper`, `blocks`, `ui`, `scrollbar`, and `debug`, with typed per-extension theme
//!    storage and `gpui-kit` theme synchronization. `gpui::view::RichDocumentEvent` reports link
//!    activations, smart chip interactions, clipboard events, selection changes, mutations, source
//!    edits, hover targets, and viewport changes.
//! 2. **Ephemeral Decorations**: [`model::decoration::DecorationProvider`] emits transient block,
//!    inline, and overlay decorations through a checked [`model::decoration::DecorationWriter`]
//!    without mutating [`model::block::Document`] or [`model::transaction::History`].
//! 3. **Spec-Bound Extensions, Queries, and Middleware**: [`model::block::BlockSpec`] and
//!    [`model::inline::InlineSpec`] bind typed payloads to custom renderers
//!    (`gpui::extension::BlockRenderer`, `gpui::extension::InlineRenderer`), typed
//!    [`model::command::ExtensionCommand`] handlers with sealed [`model::command::ReadOnly`] or
//!    [`model::command::Edit`] effects, typed [`model::query::ExtensionQuery`] handlers, and
//!    [`model::command::CommandMiddleware`] hooks.
//! 4. **Anchored Overlays and Caret Completion**: `gpui::overlay` resolves caret, selection,
//!    inline-object, block, and table anchors with flip and viewport clamping. `gpui::completion`
//!    builds multi-provider prefix, word-prefix, and manual completion menus on top of overlays.
//!
//! # Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `gpui` | Yes | Enables the `gpui` rendering, view, input, theming, overlay, completion, and emoji modules via `gpui-kit`. |
//! | `gpui-fast` | No | Enables `gpui` and forwards `gpui-kit/gpui-fast` with a compile-time backend synchronization check. |
//! | `mermaid` | No | Enables `model::extensions::mermaid::BuiltInMermaidBackend` (`merman`) for pure-Rust Mermaid SVG compilation. |
//! | `equation` | No | Enables `model::extensions::equation::BuiltInEquationBackend` (`ratex-*`) for pure-Rust LaTeX equation layout and SVG rendering. |
//! | `syntect` | No | Enables `model::extensions::syntax::SyntectBackend` (`syntect` + `two-face`) for pure-Rust code block syntax highlighting. |

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(rustdoc::broken_intra_doc_links, rustdoc::private_intra_doc_links)]

#[cfg(feature = "gpui")]
#[cfg_attr(docsrs, doc(cfg(feature = "gpui")))]
pub use gpui_kit;

#[cfg(feature = "gpui")]
#[cfg_attr(docsrs, doc(cfg(feature = "gpui")))]
pub mod gpui;
pub mod layout;
pub mod model;
pub mod prelude;
