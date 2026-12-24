# gpui-rich

A rich text document viewer and editor for GPUI applications.

`gpui-rich` renders and edits rich documents inside `gpui-kit` views with formatted text, headings, lists, tables, callouts, code blocks, images, and custom block or inline extensions. It is format-neutral: host applications supply their own markup codecs, source adapters, toolbars, and outer chrome.

## Highlights

- **Pure-Rust document model**: Hierarchical `Document` tree of `BlockNode`s with stable `BlockId`s and `version` counters, normalized `InlineContent` style spans, `\u{FFFC}` inline atomic objects, linear and rectangular `TableCells` selections, durable anchors, reversible `Transaction`/`Step` mutations with coalesced `History`, HTML/JSON codecs, rich clipboard fragments, and an optional LWW-Element-Set `CrdtSyncBridge`.
- **Headless virtualized layout engine**: Generic over `GlyphBackend` and `TextShaper` with zero GPUI dependencies under `--no-default-features`. Supports Unicode BiDi (UAX #9), UAX #14 line breaking, UAX #29 grapheme breaking, mixed-baseline runs, tab stops, justification, recursive containers and merged-cell tables, incremental `LayoutCache`, an `O(log N)` Fenwick-tree `HeightIndex`, collapsible headings, `Fill` and infinite-length `Paper` layouts, and scroll anchoring.
- **Interactive GPUI canvas**: 6-layer `RichDocumentElement` painter, command-driven `RichDocumentView` with `InteractionPolicy` gating, `RichEditor` styled framing, IME preedit (`EntityInputHandler`), pointer drag reordering, file drops, and GPUI actions scoped to the `"RichDocument"` key context.
- **Structured theming**: `RichTheme` separates tokens across `canvas`, `paper`, `blocks`, `ui`, `scrollbar`, and `debug`, synchronizes with `gpui_kit::base::Theme`, and stores typed per-extension themes.
- **Extensibility**: Ephemeral `DecorationProvider`s, spec-bound custom blocks and inline objects (`BlockSpec`, `InlineSpec`, `BlockRenderer`, `InlineRenderer`), typed `ExtensionCommand` and `ExtensionQuery` handlers, `CommandMiddleware`, anchored overlays, multi-provider caret completions, and a slash command registry.
- **Source-preserving editing hooks**: `SourceBuffer` and `SourcePresentation` let host applications project edits to exact UTF-8 source formats without baking syntax rules into `gpui-rich`.
- **Optional pure-Rust built-in extensions**: Emoji picker, Mermaid diagram rendering (`mermaid`), LaTeX equation rendering (`equation`), and `syntect` code syntax highlighting (`syntect`).

## Quick Start

Add `gpui-rich` and `gpui-kit` to your project:

```bash
cargo add gpui-rich gpui-kit
```

Register default keybindings once at application startup, construct a `RichDocumentView`, and render it with `RichEditor`:

```rust
use gpui_kit::{AppContext, Context, Entity, IntoElement, Render, Styled, Window};
use gpui_rich::prelude::*;

fn setup(cx: &mut gpui_kit::App) {
    register_default_keybindings(cx);
}

struct EditorPane {
    view: Entity<RichDocumentView>,
}

impl EditorPane {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut document = Document::new();
        document.add_paragraph(
            InlineContent::plain("Hello, gpui-rich!"),
            BlockStyle::default(),
        );

        let config = ViewConfig::default()
            .with_policy(InteractionPolicy::editable())
            .with_theme(ThemeSource::FollowApp);

        let view = cx.new(|cx| RichDocumentView::new_with_config(document, config, cx));
        Self { view }
    }
}

impl Render for EditorPane {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        RichEditor::new(&self.view).size_full()
    }
}
```

See [`examples/minimal_editor.rs`](examples/minimal_editor.rs) for a complete runnable window example:

```bash
cargo run -p gpui-rich --example minimal_editor
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `gpui` | Yes | Enables the `gpui` rendering, view, input, theming, overlay, completion, and emoji modules via `gpui-kit`. |
| `gpui-fast` | No | Enables `gpui` and forwards `gpui-kit/gpui-fast` with a compile-time backend synchronization check. |
| `mermaid` | No | Enables `BuiltInMermaidBackend` (`merman`) for pure-Rust Mermaid SVG compilation. |
| `equation` | No | Enables `BuiltInEquationBackend` (`ratex-*`) for pure-Rust LaTeX equation layout and SVG rendering. |
| `syntect` | No | Enables `SyntectBackend` (`syntect` + `two-face`) for pure-Rust code block syntax highlighting. |

## Architecture

`gpui-rich` is organized into three modules:

- **`model`** (zero GPUI dependencies): Document tree, inline spans and objects, selections, anchors, transactions, undo/redo history, commands, queries, decorations, codecs, clipboard fragments, source buffers, CRDT sync, and pure-Rust extension specs.
- **`layout`** (zero GPUI dependencies): `GlyphBackend` and `TextShaper` traits (with `MockBackend` / `MockShaper` for headless testing), mixed-baseline line composition, recursive block and table layout, incremental `LayoutCache`, and `FlowLayout` virtualization.
- **`gpui`** (gated on the `gpui` feature): `GpuiShaper`, 6-layer `RichDocumentElement`, `RichDocumentView`, `RichEditor`, `AssetProvider`, `RichTheme`, anchored overlays, completion menus, slash commands, and built-in extension plugins.

## Testing

The `model` and `layout` modules compile and run headlessly without GPUI or a display server:

```bash
# Headless unit and layout tests
cargo test -p gpui-rich --no-default-features -j 4

# Full test suite including GPUI targets and doctests
cargo test -p gpui-rich --all-targets -j 4
cargo test -p gpui-rich --doc -j 4
```

On Linux, setting `RUST_FONTCONFIG_DLOPEN=1` lets `yeslogic-fontconfig-sys` dynamically load `libfontconfig.so.1` without requiring `fontconfig-devel` headers.

## License

Licensed under either of [Apache License, Version 2.0](https://www.apache.org/licenses/LICENSE-2.0) or [MIT License](https://opensource.org/licenses/MIT), at your option.
