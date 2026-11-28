//! Pure-Rust text shaping traits, mixed-baseline line composition, and virtualized flow layout.
//!
//! This module has zero GPUI dependencies and is generic over [`GlyphBackend`] and
//! [`TextShaper`]. Headless tests and offline tools run with [`MockBackend`] and [`MockShaper`],
//! while GPU rendering uses `crate::gpui::GpuiShaper`.
//!
//! # Architecture
//!
//! * **Geometry ([`geometry`])**: Axis-aligned [`Point`], [`Size`], [`Rect`], and [`HitResult`]
//!   primitives in logical pixels.
//! * **Shaping ([`shaper`])**: [`GlyphBackend`] and [`TextShaper`] traits decoupling run shaping,
//!   font fallback, and inline object measurement from any specific graphics toolkit.
//! * **Line Composition ([`mod@line`])**: Run-segmented mixed-baseline line composer supporting
//!   Unicode BiDi (UAX #9 L1/L2 reordering), UAX #14 line breaking, UAX #29 emergency grapheme
//!   breaking, glyph cluster slicing, tab stops, alignment, and justification.
//! * **Block Layout and Caching ([`block`])**: Recursive layout for text blocks, containers
//!   (blockquotes, callouts, slotted containers), grids (tables with merged spans and column
//!   distribution), and atomic leaves. [`LayoutCache`] caches per-block layouts keyed by
//!   `(BlockId, version, width, zoom)` and respects view-only [`BlockChromeMetrics`].
//! * **Continuous Flow Virtualization ([`flow`])**: [`FlowLayout`] manages non-paginated
//!   `Fill` and `Paper` horizontal modes, maintains an `O(log N)` Fenwick-tree [`HeightIndex`],
//!   collapses adjacent vertical margins, evaluates per-view heading collapse overrides, and
//!   preserves scroll position across width or zoom changes via [`ScrollAnchor`].

pub mod block;
pub mod flow;
pub mod geometry;
pub mod line;
pub mod shaper;

pub use block::*;
pub use flow::*;
pub use geometry::*;
pub use line::*;
pub use shaper::*;
