# `gpui-rich` Library Improvement Roadmap

This roadmap tracks upcoming library-boundary improvements to `gpui-rich`, continuing from Phases 1 to 3 documented in `ARCHITECTURE.md`. Every item below is filtered to uphold `gpui-rich`'s core architectural boundaries:

* **Non-paginated core**: Continuous `Fill` and infinite-length `Paper` layout with pure-Rust `src/model` and `src/layout` (zero GPUI dependency).
* **Engine primitives and seams; host-owned chrome**: `gpui-rich` supplies layout geometry, hit-testing, anchored overlays (Layer A), completion controllers (Layer B), ephemeral decorations, `RichCommand` / `InteractionPolicy` / `CommandMiddleware`, `ViewQuery`, and `RichDocumentEvent`. Consuming apps own floating toolbars, context menus, handle kits, pickers, and file import workflows.
* **Document vs. ephemeral separation**: Overlays, placeholders, drag guides, decorations, and hover state stay outside `Document` and `History`.
* **Command-first mutations**: Every document edit flows through `RichCommand`, `CommandMiddleware`, `InteractionPolicy`, `Transaction`, and `History`.

---

## Overview

| Phase | Status | Theme | Primary Modules | Verification Gate |
| :--- | :--- | :--- | :--- | :--- |
| **Phase 4** | Completed | Command Consistency, Table Primitives & Pure-Rust Ergonomics | `src/model/{command,navigation,transaction,edit/table}.rs`, `src/gpui/view/table.rs`, `src/gpui/extension.rs` | `cargo test --no-default-features -j 4`, clippy, `docs_viewer` manual/WASM checks |
| **Phase 5** | Completed | Spatial Queries, 4-Sided Overlays & Canvas Pointer/Drag Platform | `src/layout/flow.rs`, `src/gpui/{overlay,element}.rs`, `src/gpui/view/{queries,actions,canvas_drag,input}.rs` | Layout/overlay tests, GPUI pointer and native drop integration, headless `docs_viewer_web` |
| **Phase 6** | Completed | Pluggable Input Rules, Block Decorations & Platform Polish | `src/model/decoration.rs`, `src/gpui/{completion,element}.rs`, `src/gpui/view/{structure,input}.rs` | Targeted pure-Rust and GPUI tests, clippy, `gpui-fast` check, headless `docs_viewer_web` |
| **Phase 7** | Planned | `gpui-kit` Theme & Component Consistency | `src/gpui/{theme,view,shaper,completion,emoji,mermaid,equation}.rs`, `src/gpui/view/components.rs`, `src/gpui/element/paint.rs`, `src/gpui/{mermaid,equation}/editor.rs` | `cargo test --no-default-features -j 4`, clippy, `docs_viewer` theme & component checks |

---

## Phase 4: Command Consistency, Table Primitives & Pure-Rust Ergonomics (Completed)

Establish clean command semantics, complete the pure-Rust table mutation surface, and remove friction in middleware, history, and extension testing before layering new canvas interactions on top.

### Scope

* **Decouple `NavigateTableCell` from row insertion** (`src/gpui/view/table.rs`, `src/gpui/view/commands.rs`):
  * Make `NavigateTableCell` purely non-mutating, returning `CommandOutcome::NoOp` at table boundaries.
  * Route `Tab` and `Shift+Tab` inside tables to `NavigateTableCell`, resolving forward `Tab` at the final cell in editable mode to `InsertTableRow` so middleware, events, and undo observe a distinct edit.
* **Command and navigation consistency** (`src/model/command.rs`, `src/model/navigation.rs`, `src/gpui/view/input.rs`, `src/gpui/view/actions.rs`):
  * Route smart-chip activation through a dedicated non-mutating `RichCommand` carrying `BlockId` and `InlineObjectId`, gated by `InteractionPolicy::can_activate_smart_chips`.
  * Scope `PreviousParagraph` and `NextParagraph` strictly to paragraph blocks (covering both navigation commands and shared `MoveCaret` targets).
  * Add `PageUp` / `PageDown` GPUI actions using viewport height and the existing `RichCommand::ScrollBy` command.
* **Complete table cell, row, and selection commands** (`src/model/edit/table.rs`, `src/model/command.rs`, `src/gpui/view/table.rs`):
  * Expose commands for existing model properties: toggle `TableRow.is_header`, set `TableCell.background`, and set `TableCell.valign` (`CellVAlign`).
  * Add duplicate row and duplicate column commands in `GridCommand`.
  * Support explicit `(table_id, row/col)` targeting alongside selection-based targeting, plus row/column range selection into `DocumentSelection::TableCells`, so host overlays can operate on any hovered row or column.
* **Policy-aware middleware** (`src/model/command.rs`, `src/gpui/view/commands.rs`):
  * Pass `&InteractionPolicy` (directly or via a compact `MiddlewareContext`) into `CommandMiddleware::before_command` so custom shortcuts and policy guards share one source of truth.
* **Savepoint dirty-state tracking on `History`** (`src/model/transaction.rs`):
  * Add an opaque `HistorySavepoint` token and savepoint comparison API on `History` so file-backed hosts detect clean vs. dirty state accurately across undo, redo, and branching edits.
* **Public extension command test helper** (`src/gpui/extension.rs`):
  * Expose a public execution helper on `ExtensionRegistry` (and result type) so downstream apps can unit-test custom `ExtensionCommand` handlers and undo round-trips headlessly.

### Done Criteria

* `src/model` remains zero-GPUI and `cargo test --no-default-features -j 4` passes with targeted invariant tests for paragraph navigation, savepoint tracking, and table mutations.
* `Tab` navigation in read-only tables never mutates the document or history; editable `Tab` at the last cell appends one undoable row.
* Static preview blocks smart-chip popovers and events; middleware can cancel chip activation.

---

## Phase 5: Spatial Queries, 4-Sided Overlays & Canvas Pointer/Drag Platform (Completed)

Give host applications zero-lag geometry, 4-sided anchoring, structured hit-testing, and canvas drag arbitration so floating chrome (table handles, block grips, margin annotations, context menus, synced outlines, and file importers) can live cleanly outside core `gpui-rich`.

### Scope

* **Nested block and table geometry queries** (`src/layout/flow.rs`, `src/gpui/view/queries.rs`):
  * Add window-space `ViewQuery` types that traverse `Blockquote`, `TableCell`, and `CustomContainer`:
    * `BlockBounds(BlockId) -> Option<Bounds<Pixels>>`
    * `TableGeometry(BlockId) -> Option<TableViewportGeometry>` (table rect, per-row Y spans, per-column X spans)
    * `HitTestPoint(Point<Pixels>) -> Option<HitTarget>`
* **4-sided structural overlay anchoring** (`src/gpui/overlay.rs`, `src/gpui/element.rs`):
  * Extend `OverlayAnchor` with `Block { block_id }`, `TableRow { table_id, row }`, `TableColumn { table_id, col }`, and `TableCell { table_id, row, col }`, resolved during `RichDocumentElement`'s prepaint pass.
  * Extend `OverlaySide` with `Left` and `Right` alongside `Above` and `Below`, with axis-agnostic `OverlayAlign` (`Start`, `Center`, `End`), auto-flip, and viewport/window clamping.
  * Add hover-bridge lifecycle support to `OverlayDismissPolicy` so moving the pointer from an anchor onto a passive hover overlay preserves the overlay across the gap.
* **Structured hover, context menu, and viewport events** (`src/gpui/view/actions.rs`, `src/gpui/view/input.rs`, `src/gpui/view.rs`):
  * Expose structured `HoverTarget` (`Block`, `TableCell`, `Link`, and structural table row/column/table boundaries) via view query and opt-in `RichDocumentEvent::HoverChanged`.
  * Emit `RichDocumentEvent::ContextMenuRequested { position, target }` on secondary click.
  * Emit deduplicated `RichDocumentEvent::ViewportChanged { scroll_x, scroll_y, zoom }` on scroll and zoom updates.
* **Unified drag-to-reorder session and Layer 5 drop guides** (`src/gpui/view/input.rs`, `src/gpui/element.rs`, `src/gpui/element/paint.rs`):
  * Add a pointer-capture drag session API on `RichDocumentView` that arbitrates cleanly with text selection and table column resizing.
  * Paint ephemeral Layer 5 drop indicators (horizontal bar between blocks or table rows, vertical bar between table columns) using `RichTheme` tokens.
  * Support automatic viewport-edge scrolling during active drag sessions and commit via existing `StructureCommand` / `GridCommand` moves (or a host drop callback).
* **External file drop target** (`src/gpui/view.rs`, `src/gpui/view/input.rs`, `src/gpui/element/paint.rs`):
  * Handle GPUI `ExternalPaths` drag/drop on the document canvas, painting a live ephemeral Layer 5 drop caret and emitting `RichDocumentEvent::FilesDropped { paths, pos }`.
  * Keep file reading, MIME inspection, asset ingestion, and format parsing strictly host-owned.

### Done Criteria

* Overlays anchored to nested blocks and table rows/columns track scroll and zoom with zero frame lag and clamp safely on `1x1` viewports.
* Host apps can trigger block/row/column drag sessions from Layer A overlays without triggering text selection or column divider drags.
* Dropping external paths emits the resolved `DocPos` without `gpui-rich` reading host disk files.

Native `ExternalPaths` delivery is tested through GPUI's file-drop events. The WASM backend does not expose native paths; its showcase verifies canvas interactions rather than native file forwarding.

---

## Phase 6: Pluggable Input Rules, Block Decorations & Platform Polish (Completed)

Replace hardcoded authoring rules with composable seams, extend ephemeral decorations to block level, polish Layer B completion metadata, and add native platform input and accessibility integration.

### Scope

* **Pluggable `InputRule` API with reversible Backspace** (`src/gpui/view/structure.rs`, `src/model/command.rs`):
  * Replace the hardcoded `- `, `1. `, `$$ `, and `$...$` branches in `structure.rs` with a policy-aware `InputRule` registration API on `RichDocumentView`.
  * Provide unified transaction execution and immediate Backspace-revert snapshots across built-in rules, extensions (decoupling `EQUATION_BLOCK_KIND` from core `structure.rs`), and host-registered rules.
  * Respect `policy.editing.input_rules` and granular `policy.editing.formatting.*` flags automatically.
* **Opt-in inline Markdown input rules** (`src/gpui/view/structure.rs` or built-in rule set):
  * Provide standard paired inline rules (`**bold**`, `*italic*` / `_italic_`, `` `code` ``, `~~strikethrough~~`, `[label](url)`) implemented on the `InputRule` trait, gated by `policy.editing.input_rules` and each corresponding formatting switch.
* **Layer B completion metadata and menu configuration** (`src/gpui/completion.rs`):
  * Add first-class `keywords` on `CompletionItem` to standardize alias matching across built-in (`emoji`, `equation`, `mermaid`) and host providers.
  * Render `CompletionItem::category` section headers in the default completion menu.
  * Make visible row count and menu sizing configurable, and expose scroll state on `CompletionMenuSnapshot`.
* **Block-level and empty-block placeholder decorations** (`src/model/decoration.rs`, `src/layout/block.rs`, `src/gpui/element/paint.rs`):
  * Extend `DecorationWriter` with block-level ephemeral primitives that keep `Document` and `History` untouched:
    * Empty-block ghost placeholder text painted on Layer 4.
    * Block highlight and outline frames painted on Layer 1/2 (for comments, AI diffs, or focus frames).
    * Passive left-gutter/margin visuals (such as line numbers or markers) within view-only `BlockChromeMetrics`.
* **Code block header language click hook** (`src/gpui/element/paint.rs`, `src/gpui/view/input.rs`, `src/gpui/view/actions.rs`):
  * Make the painted code-block language label an interactive hit target that emits an event or dispatches a non-mutating command (matching `CodeBlockCopied`), leaving any language picker popover host-owned.
  * Support optional view-only code block line numbers through `BlockChromeMetrics` and block decorations.
* **Trackpad pinch-to-zoom and link hover cursor feedback** (`src/gpui/view/input.rs`):
  * Route GPUI magnification/pinch gestures through `RichCommand::AdjustZoom` anchored at the pointer position.
  * Provide `Cmd`/`Ctrl` pointer-cursor feedback when hovering links in editable mode.
* **Semantic accessibility tree projection** (`src/gpui/element.rs`):
  * Project visible headings, paragraphs, lists, checklists, links, and table cells into GPUI's accessibility layer (within the capabilities exposed by `gpui-kit 0.10`).

### Done Criteria

* Core `structure.rs` contains zero hardcoded equation extension imports; custom host input rules support immediate Backspace revert identically to built-in list rules.
* Block decorations and empty-block placeholders never mutate `Document` or `History`, and stay pure Rust in `src/model/decoration.rs`.
* Formatting checks, pure-Rust layout and model invariant tests, GPUI unit and integration tests, both clippy configurations, and the `gpui-fast` all-targets check pass.

Headless Chromium exercised Markdown conversion and immediate Backspace, Ctrl-link cursor feedback, `/math` alias matching and its category header, source line numbers, and the code language-request event. Native trackpad input and OS assistive-technology delivery depend on the GPUI backend; this pass did not exercise physical gestures or a screen reader.

---

## Phase 7: `gpui-kit` Theme & Component Consistency

Align `gpui-rich`'s public wrapper, built-in UI controls, and `RichTheme` token mapping with `gpui-kit` (`gpui-base` and optional `gpui-component`) so host themes, traits, and interactive component behaviors stay consistent across core views and extensions.

### Scope

* **`gpui-base` trait conformance on `RichEditor`** (`src/gpui/view.rs`):
  * Implement `gpui_kit::base::Disableable` and `gpui_kit::base::FocusableExt` on `RichEditor`, applying a default focus ring from `theme.ui.focus_ring` when enabled alongside explicit `.focus_style(...)` refinements.
  * Keep `RichEditor`'s rustdocs aligned with its `Styled`, `Element`, and `IntoElement` implementation.
* **Align built-in interactive UI components with `gpui-kit` primitives** (`src/gpui/view/components.rs`, `src/gpui/completion.rs`, `src/gpui/emoji.rs`, `src/gpui/element/paint.rs`, `src/gpui/equation.rs`, `src/gpui/equation/editor.rs`, `src/gpui/mermaid.rs`):
  * Migrate hand-rolled `div()` controls across the dropdown menu, completion menu, smart chip popover, emoji picker tabs, and equation/Mermaid toolbars onto `gpui_kit::base` headless primitives (`button`, `tabs`, `popover`, `positioner`, `Selectable`, `Disableable`) for unified hover, active, selected, disabled, and keyboard-focus behavior.
  * Keep renderer override callbacks (`CompletionMenuRenderer`, `SmartChipPopoverRenderer`, `DropdownMenuRenderer`, `EmojiConfig::picker_renderer`) consistent across built-in popovers, and evaluate an opt-in `gpui-component` adapter feature so `gpui-component` hosts can plug in styled menus, popovers, tabs, and buttons directly.
* **Complete `gpui-kit` semantic token mapping in `RichTheme`** (`src/gpui/theme.rs`, `src/gpui/element/paint.rs`, `src/gpui/completion.rs`, `src/gpui/emoji.rs`, `src/gpui/mermaid.rs`, `src/gpui/mermaid/editor.rs`, `src/gpui/equation/editor.rs`):
  * Add `mono_font_family` to `UiTheme`, populate defaults in `RichTheme::light()` and `RichTheme::dark()`, map it from `gpui_kit::base::Theme::tokens.typography.mono` in `RichTheme::from_gpui_theme()`, and wire it into the Mermaid and equation source editors.
  * Map `gpui-base` `radius.full`, `spacing`, and UI text-size tokens (`typography.xs`, `typography.sm`) into `UiTheme` to replace hardcoded badge/hit-target radii (`px(99.0)`, `pt_to_px(3.0, zoom)`), popover paddings and gaps, and control font sizes (`10.0` to `12.5px`).
* **Align inline object font measurement with `theme.ui.font_family`** (`src/gpui/shaper.rs`, `src/gpui/element/paint.rs`, `src/gpui/emoji.rs`):
  * Pass `theme.ui.font_family` into `GpuiShaper` measurement for `InlineObject::SmartChip` so measured pill widths match painted labels when `RichTheme::from_gpui_theme` supplies a custom sans font.
  * Audit and replace remaining hardcoded `.SystemUIFont` literals in `shaper.rs` and `emoji.rs` with the resolved UI font family.
* **Consolidate `hsla_to_rgba` color conversion helper** (`src/gpui/shaper.rs`, `src/gpui/mermaid.rs`, `src/gpui/equation.rs`):
  * Deduplicate `hsla_to_rgba` from `mermaid.rs` and `equation.rs` into a single shared helper alongside `rgba_to_hsla` in `shaper.rs`.

### Done Criteria

* `RichEditor` conforms to `gpui_kit::base::{Disableable, FocusableExt}`, and built-in popovers, menus, tabs, and toolbars share consistent interactive states backed by `gpui-base` primitives and `RichTheme` tokens.
* Smart chip labels measure and paint with `theme.ui.font_family` without clipping or excess padding under custom `gpui-kit` fonts, and Mermaid/equation source editors follow `theme.ui.mono_font_family` across light, dark, and `from_gpui_theme` presets.
* `cargo fmt --all -- --check`, `cargo test --no-default-features -j 4`, `cargo clippy --no-default-features --all-targets -j 4 -- -D warnings`, `cargo clippy --all-targets -j 4 -- -D warnings`, and `cargo check --all-targets --features gpui-fast -j 4` all pass.

---

## Explicitly Out of Core Scope

These backlog items remain outside `gpui-rich` and belong in consuming apps or separate companion crates:

* **Built-in floating table handle kits (`+` bars, Notion-style row/column grip pills)** and **built-in link hover tooltip UI**: Host apps compose these directly using Phase 5's 4-sided `OverlayAnchor`, `HoverTarget`, drag sessions, and Phase 4's explicit table commands.
* **Interactive gutter controls (drag handles, `+` block inserters, clickable comment badges)**: Host apps anchor these on Layer A using `OverlayAnchor::Block` and `OverlaySide::Left`.
* **Paginated layout / page-break calculators over `FlowLayout`** and **HTML print-stylesheet presets**: `gpui-rich` stays strictly non-paginated (`Fill` and continuous `Paper`). Consuming apps wrap `HtmlCodec` output with their own print CSS when exporting to print or PDF.
