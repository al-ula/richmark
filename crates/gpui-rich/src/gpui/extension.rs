//! Extensibility Seam 3: spec-bound block and inline renderers ([`BlockRenderer`],
//! [`InlineRenderer`]), hosted GPUI `AnyElement` rendering, typed read/edit extension commands,
//! resolved payload caching, diagnostics, and [`ExtensionRegistry`].
//!
//! # Breaking changes
//!
//! * The raw `NodeExtension` trait and `register_node` / `register_typed_*` string-keyed methods
//!   have been removed. Renderers bind directly to a [`crate::model::block::BlockSpec`] or
//!   [`crate::model::inline::InlineSpec`] and are stored in separate block and inline namespaces.
//! * Raw command handlers accepting `&mut Document` and caller-supplied `mutates_document` have
//!   been removed. Commands implement [`crate::model::command::ExtensionCommand`] with a sealed
//!   [`crate::model::command::ReadOnly`] or [`crate::model::command::Edit`] effect and register through
//!   [`ExtensionRegistry::register_read_command`] or [`ExtensionRegistry::register_edit_command`].
//!
//! # Example
//! ```rust
//! use gpui_rich::gpui::extension::{ExtensionRegistry, ReadCommandOutcome};
//! use gpui_rich::model::command::{Edit, ExtensionCommand, ReadOnly};
//! use gpui_rich::model::transaction::Transaction;
//!
//! #[derive(Debug)]
//! struct InspectBadge;
//! impl ExtensionCommand for InspectBadge {
//!     const ID: &'static str = "acme.badge.inspect";
//!     type Effect = ReadOnly;
//! }
//!
//! #[derive(Debug)]
//! struct RenameBadge {
//!     label: String,
//! }
//! impl ExtensionCommand for RenameBadge {
//!     const ID: &'static str = "acme.badge.rename";
//!     type Effect = Edit;
//! }
//!
//! let mut registry = ExtensionRegistry::new();
//! registry
//!     .register_read_command::<InspectBadge>(|_command, _context| ReadCommandOutcome::Executed)
//!     .unwrap();
//! registry
//!     .register_edit_command::<RenameBadge>(|_command, _context| Some(Transaction::new(Vec::new())))
//!     .unwrap();
//! ```
//!
//! A read command handler cannot return a [`Transaction`]:
//! ```compile_fail
//! use gpui_rich::gpui::extension::ExtensionRegistry;
//! use gpui_rich::model::command::{ExtensionCommand, ReadOnly};
//! use gpui_rich::model::transaction::Transaction;
//!
//! #[derive(Debug)]
//! struct InspectBadge;
//! impl ExtensionCommand for InspectBadge {
//!     const ID: &'static str = "acme.badge.inspect";
//!     type Effect = ReadOnly;
//! }
//!
//! let mut registry = ExtensionRegistry::new();
//! let _ = registry.register_read_command::<InspectBadge>(|_command, _context| {
//!     Some(Transaction::new(Vec::new()))
//! });
//! ```
//!
//! Registering a `ReadOnly` command as an edit command also fails at compile time:
//! ```compile_fail
//! use gpui_rich::gpui::extension::ExtensionRegistry;
//! use gpui_rich::model::command::{ExtensionCommand, ReadOnly};
//! use gpui_rich::model::transaction::Transaction;
//!
//! #[derive(Debug)]
//! struct InspectBadge;
//! impl ExtensionCommand for InspectBadge {
//!     const ID: &'static str = "acme.badge.inspect";
//!     type Effect = ReadOnly;
//! }
//!
//! let mut registry = ExtensionRegistry::new();
//! let _ = registry.register_edit_command::<InspectBadge>(|_command, _context| {
//!     Some(Transaction::new(Vec::new()))
//! });
//! ```

use crate::gpui::theme::RichTheme;
use crate::gpui::view::RichDocumentView;
use crate::layout::geometry::{Insets, Size, pt_to_px};
use crate::layout::shaper::InlineBoxMetrics;
use crate::model::anchors::{FOOTNOTE_BODY_KIND, FOOTNOTE_REFERENCE_KIND};
use crate::model::block::{
    BlockId, BlockShape, BlockShapeKind, BlockSpec, Document, ListId, block_kinds,
};
use crate::model::clipboard::ClipboardCustomFormatter;
use crate::model::command::{
    CommandEffectKind, CommandResolution, Edit, ExtensionCommand, ExtensionInvocation,
    InteractionPolicy, ReadOnly, RichCommand,
};
use crate::model::components::{DROPDOWN_KIND, PLACEHOLDER_KIND, VARIABLE_KIND};
use crate::model::inline::{InlineObjectId, InlineSpec, InlineVAlign};
use crate::model::navigation::SearchState;
use crate::model::payload::CustomPayload;
use crate::model::query::{ActiveTableContext, ExtensionQuery, QueryError};
use crate::model::selection::DocumentSelection;
use crate::model::style::{RgbaColor, SharedStr};
use crate::model::transaction::{HistoryMergeGroup, Transaction};
use gpui_kit::{AnyElement, App, Bounds, Context, Pixels, Window};
use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, Weak};

mod renderer_api;
pub use renderer_api::{
    BlockChromeMeasureContext, BlockLeafMeasureContext, BlockRenderContext, BlockRenderer,
    CustomRenderOutput, DirectPaintCallback, ExtensionDiagnostic, ExtensionDiagnosticKind,
    ExtensionNamespace, ExtensionNodeTarget, ExtensionPlugin, ExtensionRegistrationError,
    InlineMeasureContext, InlineRenderContext, InlineRenderer, QueryContext, ReadCommandContext,
    ReadCommandOutcome,
};

mod renderer_adapters;
pub use renderer_adapters::EditCommandContext;
pub(crate) use renderer_adapters::{
    BlockCallbackResult, ErasedBlockRenderContext, ErasedBlockRenderer, ErasedInlineMeasureContext,
    ErasedInlineRenderContext, ErasedInlineRenderer, InlineCallbackResult,
};
use renderer_adapters::{BlockRendererAdapter, InlineRendererAdapter};

mod registry;
pub use registry::{CommandExecutionResult, ExtensionRegistry};

#[cfg(test)]
mod tests;
