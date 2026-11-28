# `gpui-rich` Architecture

`gpui-rich` is a non-paginated, Google Docs-style rich text editor and renderer on `gpui-kit` (GPUI). It is organized as a single Rust crate with three layers: pure-Rust `src/model`, pure-Rust `src/layout`, and feature-gated `src/gpui` targeting `gpui-kit 0.10` (`default-features = false`, optional `gpui-fast`, `mermaid`, and `equation` features). Interactive showcase apps live in `examples/docs_viewer.rs` (desktop) and `examples/docs_viewer_web/` (WebAssembly).

---

## 1. Core Design Decisions

| Area | Implemented Design | Key Files |
| :--- | :--- | :--- |
| **Horizontal Canvas Modes** | `HorizontalLayout::Fill` (edge-to-edge responsive reflow) and `HorizontalLayout::Paper(PaperSpec)` (continuous infinite-length paper sheet with fixed typographic width, centered on a neutral desk backdrop, horizontal scroll when narrower or zoomed in). | `src/model/style.rs`, `src/layout/flow.rs`, `src/gpui/element.rs` |
| **Document Model** | Hierarchical `BlockNode` tree with monotonic `BlockId` + `version`, structural `BlockKind::{Text, Container, Grid, Leaf}` with open semantic `kind` strings and typed `CustomPayload`, normalized contiguous `StyleSpan`s, `\u{FFFC}` inline object sentinels, cached UTF-8/UTF-16 offsets, `DocPos` + `Affinity`, `DocumentSelection` (`Text` and `TableCells`), and `Transaction` / `Step` + coalesced `History`. | `src/model/block.rs`, `src/model/inline.rs`, `src/model/selection.rs`, `src/model/transaction.rs` |
| **Command & Query Pipeline** | `RichDocumentView` owns user/programmatic command dispatch, host configuration, and typed reads. GPUI actions use the `"RichDocument"` key context. `CommandMiddleware`, `InteractionPolicy`, and `RichDocumentEvent` govern and report command execution; `ModelQuery` and `ViewQuery` do not execute actions. | `src/model/command.rs`, `src/model/query.rs`, `src/gpui/view/commands.rs`, `src/gpui/view/queries.rs` |
| **Text Shaping & BiDi** | Run-segmented line composer over `WindowTextSystem::shape_line`, decoupled behind `GlyphBackend` and `TextShaper`. Headless tests use `MockShaper`; GPUI uses `GpuiShaper` with native font fallback, full Unicode BiDi (UAX #9 L1/L2 reordering), `theme.ui.font_family`-aligned inline object measurement, shared `rgba_to_hsla` / `hsla_to_rgba` conversion, `OnceLock`-cached font resolution, and Linux COLRv1 emoji rasterization (`skrifa` + `tiny-skia`). | `src/layout/shaper.rs`, `src/gpui/shaper.rs`, `src/gpui/emoji/colrv1.rs` |
| **Line Composition & Virtualization** | Mixed-baseline line composer with UAX #14 wrapping, UAX #29 emergency grapheme breaking, glyph cluster slicing, tab stops, alignment/justification, incremental `LayoutCache` keyed by `(BlockId, version, width, zoom)`, Fenwick tree `HeightIndex` (`O(log N)` prefix sum and `index_at_y`), margin collapsing, collapsible headings, `(BlockId, local_y_offset)` scroll anchoring, and view-only `StyleSheet` overlays + `BlockChromeMetrics`. | `src/layout/line.rs`, `src/layout/block.rs`, `src/layout/flow.rs` |
| **GPUI Canvas, Overlays & Input** | Single unified `RichDocumentElement` painting 6 strict z-order layers plus deferred anchored overlays (Layer A) and caret completion menus (Layer B). `RichDocumentView` hosts `EntityInputHandler` (UTF-16 IME + ephemeral preedit), scrolling, anchored zoom, selection, clipboard, and table/image interactions; `RichEditor` provides a `Styled`, `Disableable`, and `FocusableExt` framing wrapper. | `src/gpui/element.rs`, `src/gpui/element/paint.rs`, `src/gpui/view.rs`, `src/gpui/overlay.rs`, `src/gpui/completion.rs` |

### System Data Flow

```mermaid
flowchart TD
    subgraph Model["src/model (pure Rust)"]
        Doc["Document Tree (BlockNode, BlockId, version)"]
        Inline["InlineContent (UTF-8 + StyleSpans + U+FFFC Objects)"]
        Sel["Addressing (DocPos, Affinity, Text & TableCells)"]
        Cmd["RichCommand, InteractionPolicy, Middleware & Queries"]
        Tx["Transactions & Coalesced History (Step, ChangeSet)"]
    end

    subgraph Layout["src/layout (pure Rust)"]
        Shaper["GlyphBackend + TextShaper (GpuiShaper / MockShaper)"]
        Line["Line Composer (BiDi, UAX #14, Shared Baseline, Tabs, Justify)"]
        Cache["Incremental LayoutCache + Recursive Block/Table Layout"]
        Flow["FlowLayout (Fill / Paper, Fenwick HeightIndex, Scroll Anchor)"]
    end

    subgraph Render["src/gpui (feature = gpui, gpui-kit 0.10)"]
        View["RichDocumentView & RichEditor (IME, Events, Overlays, Completion)"]
        Elem["RichDocumentElement (request_layout / prepaint / 6-Layer paint)"]
        Ext["ExtensionRegistry, Decorations & Built-in Plugins"]
    end

    Doc --> Cache
    Inline --> Shaper
    Tx --> Cache
    Shaper --> Line
    Line --> Cache
    Cache --> Flow
    Flow --> Elem
    View --> Cmd
    Cmd --> Tx
    View --> Elem
    Sel --> View
    Ext --> Elem
    Ext --> Cmd
    Flow --> View
```

### Paint Layer Z-Order (`RichDocumentElement`)

| Layer | Painted Content |
| :--- | :--- |
| **0. Canvas & Paper** | Fluid canvas (`Fill`) or desk backdrop + infinite-length paper sheet with border and `BoxShadow` (`Paper`). Transparent canvas alpha skips full-viewport fills so `RichEditor` outer framing shows through. |
| **1. Block Chrome** | Table cell fills and borders, blockquote accent bar, code block rounded frame, language label, and `Copy` button, horizontal rule, list gutter markers (vector quads for checklists), heading collapse chevrons (`▾`/`▸`). |
| **2. Selection & Highlights** | Text selection rects (across top-level, blockquote, and table leaf blocks), rectangular `TableCells` grid highlights, and Layer 2 inline decoration backgrounds (find matches, comment highlights). |
| **3. Inline Backgrounds** | Text highlight colors and rounded inline code pills. |
| **4. Foreground Content** | Monochrome glyphs, color emoji, solid and wavy underlines (including spellcheck decorations), strikethroughs, per-glyph syntax color overrides, smart chip pills, decoded inline images and resize handles, footnote refs, hosted custom renderers, and optional debug baseline/line-rect overlay. |
| **5. Overlays & Scrollbars** | Active caret, inline ghost text, collaborator carets, reorder guides and native file-drop caret, and vertical/horizontal scrollbar thumbs. |
| **Deferred Draw Pass** | Layer A anchored overlays (`OverlayZLayer::Passive`, `Interactive`, `Menu`) and Layer B completion popovers painted outside the document clip mask. |

---

## 2. Host Application Boundary & Policy

`gpui-rich` owns core document commands, layout, rendering, and GPUI actions while keeping application chrome, keymap policy, and host workflows decoupled:

* **Owned by `gpui-rich`**:
  * `dispatch_command` and `dispatch_programmatic_command` share a `RichCommand` dispatcher with middleware, stable command IDs, and `RichDocumentEvent`. Only user commands are subject to `InteractionPolicy`; the programmatic path is for trusted hosts, not user-facing toolbar buttons.
  * `ViewConfig` initializes host-owned settings. `configure(ViewConfigPatch, cx)` updates them without document history, revision, or sync. Policy groups `reading` and `editing` switches; parents mask their children without resetting them.
  * `query(...)` reads typed model and view state. `ExtensionRequest(&query)` runs a registered extension query; `CommandAllowed(&command)` checks registration and user policy, not applicability or middleware.
  * `gpui_kit::actions!` (`rich_document::*`) are scoped to `"RichDocument"`; `register_default_keybindings(cx)` is opt-in. IME preedit stays ephemeral, while committed range replacements dispatch `RichCommand::ReplaceText`. Typing bursts coalesce; explicit replacements commit atomically.
* **Owned by the consuming host app**:
  * Application chrome (toolbars, menus, find bar UI, outline sidebar, command palette, custom floating handles) built with `gpui-kit` / `gpui-component` and dispatching `RichCommand` or GPUI actions.
  * Keymap customization (using `register_default_keybindings(cx)` or binding custom app keymaps / modal modes to `gpui_rich::gpui::*` actions).
  * App-level workflows (file open/save, export, comments, AI actions, asset fetching) composed over `RichCommand`, `ViewQuery`, `AssetProvider`, and `Transaction`.

```rust
use gpui_rich::gpui::{ConfigChange, ViewConfigPatch, ViewState};

let mut policy = view.query(ViewState).policy;
policy.editing.enabled = false;
view.configure(
    ViewConfigPatch { policy: ConfigChange::Set(policy), ..Default::default() },
    cx,
);
```

`InteractionPolicy` governs user interactions independently of rendering and codecs. A host requiring Markdown-only import/export configures `MarkdownCodec` separately.

---

## 3. Extensibility Architecture

`gpui-rich` keeps built-in prose fast while exposing structured extension seams:

1. **Theming & Host Events (`RichTheme` + `EventEmitter<RichDocumentEvent>`)**:
   * `RichTheme` (`src/gpui/theme.rs`) separates visual tokens across `canvas`, `paper`, `blocks`, `ui`, `scrollbar`, and `debug`, with `light()`, `dark()`, `from_gpui_theme()` (mapping `gpui_kit::base::Theme` colors, sans/mono typography, text sizes, spacing, radii, and shadows), and typed per-extension overrides via `extension_theme::<T>()`.
   * Built-in popovers, menus, tabs, and extension headers use `gpui_kit::base` primitives (`Button`, `Tabs`, `Tab`) styled from `RichTheme` tokens while preserving optional renderer override callbacks (`CompletionMenuRenderer`, `SmartChipPopoverRenderer`, `DropdownMenuRenderer`, `EmojiConfig::picker_renderer`).
   * `RichDocumentEvent` emits `LinkActivated`, `SmartChipActivated`, `CodeBlockCopied`, `SelectionChanged`, `DocumentMutated`, `SourceEdited`, and `CommandExecuted`.
   * Hover events are opt-in; the current target remains queryable without subscribing. Secondary presses request a host-owned context menu with a structured target. Viewport events report deduplicated effective scroll offsets and zoom after layout.
2. **Ephemeral Decorations (`DecorationProvider`)**:
   * Computes transient visual overlays (`InlineDecoration` and `OverlayDecoration`) at layout/paint time through a validated `DecorationWriter` without mutating `Document` or `History`.
   * Feeds Layer 2 (find and comment highlights), Layer 4 (syntax foreground colors and spellcheck underlines), and Layer 5 (ghost text and remote carets).
3. **Spec-Bound Extensions, Queries & Middleware (`ExtensionRegistry` + `ExtensionPlugin`)**:
   * Blocks and inline objects bind to typed `BlockSpec` and `InlineSpec` descriptors rendered by `BlockRenderer` / `InlineRenderer` (supporting direct immediate-mode paint and hosted GPUI `AnyElement` children).
   * Typed `ExtensionCommand` handlers declare a sealed `ReadOnly` or `Edit` effect (`register_read_command` / `register_edit_command`). `ReadOnly` handlers may perform non-document actions such as opening a picker; only queries are observation-only.
   * `CommandMiddleware` intercepts commands (`before_command` -> `Continue | Cancel | Replace`) and observes committed edits (`after_transaction(&ChangeSet)`), powering read-only guards, auto-save debouncing, and CRDT sync.
4. **Anchored Overlays (Layer A) & Completion Controller (Layer B)**:
   * `src/gpui/overlay.rs` resolves caret, selection, inline-object, block, table row, column, and cell anchors in prepaint. All four sides support flip and clamping. Hover overlays can stay open across the gap between the anchor and the popup.
   * `src/gpui/completion.rs` builds multi-provider prefix, word-prefix, and manual completion sessions on Layer A with sync-first results, race-free async updates, optional detail cards and ghost text, and atomic undo acceptance. Providers can match item keywords; the default menu displays category headers, and hosts can configure sizing and read the active scroll window.
5. **Canvas geometry and pointer capture**:
   * `BlockBounds`, `TableGeometry`, and `HitTestPoint` project the current layout into window coordinates, including nested containers and table cells. `CurrentHoverTarget` reports the last canvas pointer target.
   * A host grip can start a `CanvasDragSource` reorder on primary press. The view captures the gesture instead of starting text selection or column resizing, scrolls near viewport edges, and commits through the existing undoable sibling/grid commands.
   * Native `ExternalPaths` drops provide a preview caret and emit `FilesDropped` with the resolved `DocPos`. Opening files, inspecting formats, and inserting content belong to the host.
   * Pinch events adjust zoom around the viewport-local gesture position. Editable links use Cmd/Ctrl for pointer feedback and activation; reader mode follows links without modifiers.
   * The canvas projects visible semantic document nodes into GPUI's accessibility tree when the backend activates accessibility; custom extension surfaces continue to expose their own semantics.

### Built-In Extensions

* **Mermaid (`mermaid` feature, `src/model/mermaid.rs`, `src/gpui/mermaid.rs`)**: `MermaidSpec` (`BlockKind::Leaf`, kind `"mermaid"`), `MermaidBackend`, `BuiltInMermaidBackend` (`merman`), `MarkdownCodec` ```` ```mermaid ```` round-tripping, two-tier async SVG + `RenderImage` caching with stale-while-revalidate zoom, live split source editing, and direct diagram label editing.
* **LaTeX Equations (`equation` feature, `src/model/equation.rs`, `src/gpui/equation.rs`)**: `EquationBlockSpec` and `InlineEquationSpec`, `BuiltInEquationBackend` (`ratex-*`), async SVG rasterization with exact TeX baseline depth alignment, in-place block editing, and Layer A popover editing for inline math.
* **Emoji (`src/gpui/emoji.rs`)**: `EmojiExtension` providing `/emoji` Layer A picker overlay, `:shortcode` Layer B completion with MRU ranking, insertion strictly through `RichCommand::InsertText`, and Linux COLRv1 glyph rasterization (`src/gpui/emoji/colrv1.rs`).

---

## 4. Core Subsystem Contracts

### `gpui-kit` Integration & Native Code Blocks

* `src/model` and `src/layout` remain pure Rust with zero GPUI or `gpui-kit` dependencies (`cargo test --no-default-features -j 4`).
* The default `gpui` feature depends on `gpui-kit = { version = "0.10", default-features = false }` (keeping `gpui-component` and `gpui-kit-assets` optional for host apps) and forwards `gpui-fast` with a compile-time `gpui_kit::GPUI_FAST` assertion.
* Code blocks (`BlockKind::Text`, kind `block_kinds::CODE_BLOCK`) stay native to `layout` and `RichDocumentElement` so documents retain unified cross-block selection, a single `Transaction`/`History` stack, and pure-Rust layout virtualization. `BlockChromeMetrics::code_line_number_gutter_pt` enables source line numbers without mutating the document. Activating the language label emits `CodeBlockLanguageRequested`; the host owns any language picker.
* `DecorationProvider` attaches ephemeral block highlights and outlines to Layer 2 and empty-block placeholders and passive gutter labels to Layer 4, alongside the existing inline syntax decorations. These primitives never touch `Document` or `History`.

### Inline Image Assets

* **Linked**: Non-blank path or URI resolved by a host-supplied `AssetProvider` (`MemoryAssetProvider`, `FileAssetProvider`) via `RichDocumentView::with_asset_provider`. `gpui-rich` never fetches remote URIs directly; use `FileAssetProvider` only with trusted documents.
* **Bundled**: Base64 `data:image/...` URIs from Markdown or HTML decode in the background without a provider; invalid payloads paint the standard error placeholder.
* `ImageAssetId::new` rejects blank sources and `source()` distinguishes linked and bundled references while keeping native JSON unchanged.

### Document Editing Contracts

* **Clipboard and grids**: `ClipboardFragment` distinguishes open text edges from block boundaries and preserves whole tables and containers. New inline copies receive destination-local identities; inverse edits restore original identities. Grid selections use visual coordinates and expand to include intersecting merged cells. Rectangular paste overwrites occupied cells only when source and destination span boundaries match.
* **Page settings and heading visibility**: Margins and layout mode are reversible, serialized document metadata. The block CRDT does not replicate document-wide layout metadata. Interactive heading collapse is per view and affects navigation and search without changing JSON or undo history. `SetHeadingCollapseDefault` edits the saved heading value.
* **Go To and Find**: `RichCommand::Navigation` targets exact positions, headings, adjacent paragraphs/tables, and visual cells; reveals measure the actual caret and scroll both axes without modifying history. Find is visible-only by default, wraps in reading order, and supports literal or regex queries. An empty `Find` query clears highlights and reports `Executed` when search state changes; the find bar UI and shortcuts stay host-owned. Replace All runs as one undoable literal transaction that never crosses inline objects.
* **Components and editable slots**: `RichCommand::Component` edits document-owned dropdown choices (per chip) and variables (shared). Captured building blocks (such as `BuildingBlock::task_tracker`) insert independent editable nodes in one transaction. `TableBlock::cell_column_mismatches` is advisory and never rejects typing or paste. `BlockKind::slotted_container` binds named native text children sharing document caret, selection, IME, and history, stacking automatically on narrow widths.
* **Source-backed editing**: `RichDocumentView::new_source` edits an exact UTF-8 `SourceBuffer`. `SourcePresentation` can hide syntax, style inline text, and display native block previews without changing the source. `MarkdownSourcePresentation` projects Markdown inline formatting, fenced code, Mermaid (with a renderer installed), and tables. Entering a block preview exposes its source for editing; `reveal_source(true)` shows the whole file literally. `SourceEdited` reports applied byte maps across edits and undo/redo while native rich JSON remains unchanged.
* **Structure, references, codecs, and sync**: Sibling block moves preserve IDs, ordered lists support explicit restart/continuation, and `GridCommand` provides row/column moves, stable sorting, and cell subdivision. Bookmarks map through edits; pageless footnotes keep editable end-of-document bodies numbered in reading order. `CodecRegistry` provides `MarkdownCodec`, `HtmlCodec`, and `JsonCodec`. Optional CRDT sync (`CrdtSyncBridge`, fractional `OrderKey` LWW-Element-Set with tombstones) attaches over `CommandMiddleware::after_transaction`.
* **Input rules**: `policy.editing.input_rules` allows policy-gated `InputRule` implementations to plan typed conversions. List prefixes are built in, equation rules are installed by the equation extension, and `register_markdown_input_rules` opts into paired marks and links. All rules commit atomically and immediate Backspace applies the inverse with the literal trigger restored.
