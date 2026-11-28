//! Pure-Rust document model, transactions, commands, queries, clipboard, and codecs.
//!
//! This module has zero GPUI dependencies and compiles under `--no-default-features`.
//!
//! # Core Building Blocks
//!
//! * **Document Tree ([`block`], [`inline`], [`style`], [`payload`])**: [`Document`] holds a tree
//!   of [`BlockNode`] values identified by monotonic [`BlockId`]s and `version` counters. Each
//!   block has one of four structural shapes in [`BlockKind`] (`Text`, `Container`, `Grid`,
//!   `Leaf`) paired with a semantic kind string and optional [`CustomPayload`]. Text blocks store
//!   [`InlineContent`] with normalized contiguous [`StyleSpan`] runs and `\u{FFFC}` inline object
//!   sentinels ([`InlineObject`]).
//! * **Addressing and Selection ([`selection`], [`navigation`], [`anchors`])**: [`DocPos`] and
//!   [`Affinity`] address UTF-8 offsets within leaf text blocks; [`DocumentSelection`] represents
//!   either a linear text range or a rectangular `TableCells` selection. [`AnchorStore`] tracks
//!   durable bookmarks and pageless footnote bodies through edits.
//! * **Mutations and Undo/Redo ([`transaction`], [`edit`], [`command`])**: All document mutations
//!   compile to reversible [`Step`]s inside a [`Transaction`] and record coalesced [`History`]
//!   entries. [`RichCommand`] unifies viewer navigation, formatting, structural edits, table grid
//!   operations, and typed [`ExtensionCommand`]s behind [`InteractionPolicy`] and
//!   [`CommandMiddleware`].
//! * **Queries and Decorations ([`query`], [`decoration`])**: [`ModelQuery`] provides read-only
//!   inspections and codec exports. [`DecorationProvider`] produces ephemeral layout/paint
//!   overlays without mutating [`Document`] or [`History`].
//! * **Serialization, Source Buffers, and Sync ([`codec`], [`clipboard`], [`source`], [`sync`])**:
//!   [`CodecRegistry`] dispatches built-in [`MarkdownCodec`], [`HtmlCodec`], and [`JsonCodec`]
//!   conversions. [`ClipboardFragment`] preserves rich spans, containers, and tables across
//!   HTML/plain-text copy and paste. [`SourceBuffer`] and [`SourcePresentation`] power exact
//!   UTF-8 source-backed editing. [`CrdtSyncBridge`] attaches an optional LWW-Element-Set CRDT
//!   over [`CommandMiddleware::after_transaction`].
//! * **Components and Built-In Extensions ([`components`], [`mermaid`], [`equation`])**:
//!   Document-owned dropdowns, variables, and building blocks, plus pure-Rust specs, commands,
//!   and optional compilers for Mermaid diagrams (`mermaid` feature) and LaTeX equations
//!   (`equation` feature).

pub mod anchors;
pub mod block;
pub mod clipboard;
pub mod codec;
pub mod command;
pub mod components;
pub mod decoration;
pub mod edit;
pub mod equation;
pub mod inline;
pub mod mermaid;
pub mod navigation;
pub mod payload;
pub mod query;
pub mod selection;
pub mod source;
pub mod style;
pub mod sync;
pub mod transaction;

pub use anchors::*;
pub use block::*;
pub use clipboard::*;
pub use codec::*;
pub use command::*;
pub use components::*;
pub use decoration::*;
pub use edit::*;
pub use equation::*;
pub use inline::*;
pub use mermaid::*;
pub use navigation::*;
pub use payload::*;
pub use query::*;
pub use selection::*;
pub use source::*;
pub use style::*;
pub use sync::*;
pub use transaction::*;
