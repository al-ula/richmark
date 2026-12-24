# Workspace Agent Rules

## `gpui-rich` Architecture Invariants

`crates/gpui-rich` implements a non-paginated, Google Docs-style rich text renderer on GPUI designed to grow cleanly into a full editor. Paths in this section are relative to that crate.

* `src/model.rs` + `src/model/` (pure Rust, zero GPUI dependency): Hierarchical `BlockNode` tree with stable `BlockId` and `version`, `InlineContent` with normalized contiguous `StyleSpan`s and `\u{FFFC}` sentinels for inline atomic objects, `DocPos` + `Affinity` addressing, `DocumentSelection`, `RichCommand` / `CommandOutcome`, `Transaction` / `Step` mutations with `History` undo/redo, clipboard/HTML codecs, and structural/table edits (`src/model/edit/{structure,table}.rs`).
* `src/layout.rs` + `src/layout/` (pure Rust, zero GPUI dependency): Generic over `GlyphBackend` and `TextShaper` so headless tests run via `MockShaper` without a GPU window (`cargo test --no-default-features -j 4`). Owns mixed-baseline line composition, UAX #14 wrapping, glyph slicing, tab stops, justification, recursive table/blockquote layout, incremental `LayoutCache`, Fenwick tree `HeightIndex`, collapsible headings, `HorizontalLayout::Fill` vs infinite-length `Paper(PaperSpec)`, and `(BlockId, local_y_offset)` scroll anchoring.
* `src/gpui.rs` + `src/gpui/` (gated on the default-on `gpui` feature using `gpui-kit 0.10`, `default-features = false`, optional `gpui-fast` feature): `GpuiShaper` over `WindowTextSystem::shape_line`, unified `RichDocumentElement` (`src/gpui/element.rs` + `src/gpui/element/paint.rs`) painting 6 strict z-order layers, and command-driven `RichDocumentView` (`src/gpui/view.rs` + `src/gpui/view/*.rs`, routing editing operations through `RichCommand` + `dispatch_command` and `gpui_kit::actions!` scoped to `"RichDocument"`).
* `examples/minimal_editor.rs`: Standalone example of a format-neutral rich editor.
* **Keep `gpui-rich` a general-purpose editor component.** Core editing, layout, rendering, and source mapping must not assume a host application, source format, or specific plugin. Use format-neutral interfaces; let hosts supply syntax and editing policy. Markdown codecs, source adapters, typing rules, and Markdown-specific examples belong in `crates/richmark`. Keep optional extensions behind generic registration APIs; core code must not special-case them.

## Richmark Application Rules

These apply to `crates/richmark`:

* Use `gpui-kit` components for UI instead of building custom equivalents.
* Back user-facing app actions with app commands wherever practical. UI handlers dispatch commands for changes and read state through queries. Delegate editor operations to `gpui-rich`.
* Keep command and setting coverage complete across Richmark surfaces: whenever adding a user-facing setting or command, wire it through `AppCommand` / `AppQuery`, stable `command_id()` + `EditableSetting` policy, `AppSettings` persistence (when persisted), the Settings dialog, the Command Palette, and `RemoteQuery` as applicable.
* Verify UI changes against `just web-serve` with a headless browser. Prefer the harness browser, falling back to installed headless Chromium.

### Dependency Note (Linux + `gpui-kit`)

On Linux, `gpui-kit` transitively uses `yeslogic-fontconfig-sys`, which queries `pkg-config` for `fontconfig.pc` unless `dlopen` is enabled. `.cargo/config.toml` sets `RUST_FONTCONFIG_DLOPEN = "1"` so builds dynamically load `libfontconfig.so.1` without requiring `fontconfig-devel` headers.

## Rust Coding Guidelines

* Comments explain "why" for tricky or non-obvious code only. Avoid comments that summarize what code does.
* Prefer extending existing files over creating new ones. Add a new file only for a new logical component, and avoid many small files.
* Keep each source file under 600 lines. Split larger files along logical module boundaries.
* Avoid `unwrap()` and `expect()` in library and application code. Propagate errors with `?` or handle them explicitly. Avoid panicking indexing or slicing by using `.get()` and checked access whenever bounds are uncertain.
* Never silently discard errors with `let _ =` on fallible operations:
  * Propagate with `?` when the caller should handle the error.
  * Log errors when intentional ignoring needs visibility.
  * Use `match` or `if let Err(...)` for explicit recovery.
* Never create `mod.rs` or `<module>_<submodule>.rs`. Use `src/<module>.rs` + `src/<module>/<submodule>.rs` naming with descriptive module paths.
* When adding a new module or file, check whether related sibling modules need restructuring under a shared parent module (for example, grouping closely related or shared-prefix files into `src/<module>.rs` + `src/<module>/`).
* Implement strictly what is requested. Avoid speculative features or unrequested additions.
* Use full words for variable names without abbreviations (for example, `queue`, `index`, `context`), except framework-idiomatic names such as GPUI's `cx`.
* Use `cargo add` to add crate dependencies.
* Prefer rustdocs (`///` and `//!`) for documenting current code and architecture over separate standalone documentation files. Keep crate-level (`src/lib.rs`) and module-level (`src/model.rs`, `src/layout.rs`, `src/gpui.rs`) rustdocs up to date as the architecture evolves. Plans (such as `ROADMAP.md`) are outside this rule and belong in the repository:
  * Update the active plan file when finishing a step or phase to record completed work and current status.
  * Clean up completed plans once all phases finish, folding any lasting architectural changes into rustdocs and removing or archiving the finished plan file.

## UI Design Guidelines

* **Keep UI copy minimal**: Use concise labels, icons, and direct visual cues. Omit tooltips, subtitles, explanatory prose, helper paragraphs, and redundant descriptions wherever the control or state is already obvious.
* **Use a simple, functional style**: Keep interfaces clean, understated, and focused on the user's task. Avoid decorative chrome, visual clutter, unnecessary borders, and superfluous animations.
* **Follow core design principles**:
  * **Visual hierarchy**: Differentiate primary actions, secondary controls, and supporting metadata through scale, weight, contrast, and spacing.
  * **Alignment and spacing**: Use consistent spacing scales, clear grouping by proximity, and clean alignment across panels, toolbars, and popovers.
  * **Consistency and restraint**: Reuse established patterns, controls, and theme tokens so similar elements behave and look alike. Reserve accent colors for meaningful emphasis and active states.
  * **Clarity and affordance**: Make interactive states (hover, active, focus, disabled) clear, maintain readable contrast, and keep layouts calm and scannable. Reserve muted text and icon colors (`muted_foreground`, `canvas.muted_text`) for disabled controls, footnotes, captions, placeholders, and non-interactive metadata. Use full-contrast foreground tokens (`foreground`, `ui.control_foreground`, `ui.primary_foreground`) for enabled clickable buttons, icons, tabs, and navigation items.

## `gpui-rich` UI & Styling Guidelines

* **Keep `RichTheme` domains strictly separated (`src/gpui/theme.rs`)**: Every token belongs to one domain (`canvas`, `paper`, `blocks`, `ui`, `scrollbar`, `debug`). Scope `paper.*` exclusively to the Layer 0 paper sheet, `blocks.*` exclusively to built-in document blocks and inline content, and `canvas.selection_background` exclusively to text selection. Use `theme.ui.*` for all popovers, menus, buttons, dividers, embedded cards, inputs, resize handles, and error states.
* **Avoid hardcoded UI visual constants**: Source colors (including search highlights and error states), UI font families (`theme.ui.font_family`), radii, and shadows from `RichTheme`. Keep `RichTheme::light()`, `RichTheme::dark()`, and `RichTheme::from_gpui_theme()` (mapping `gpui_kit::base::Theme`'s `colors`, `radius`, `typography`, and `shadow` tokens) updated whenever adding tokens.
* **Provide complete interactive states on UI controls**: Floating popovers and menus must apply `theme.ui.popover_{background, border, radius, shadow}` and `theme.ui.font_family`. Interactive buttons, tabs, header pills, and menu rows must define hover and selected/active states using `theme.ui.{control_*, item_*, primary_*}`.
* **Support `RichEditor` framing and safe small-viewport geometry**: Preserve transparent Layer 0 handling (`alpha <= 0.0` skips full-viewport fills) so callers can style outer borders, backgrounds, radii, and focus rings via `RichEditor` (`Styled`). Guard all viewport-derived `.clamp(min, max)` calculations so `1x1` initial web/GPUI viewports never panic.
* **Keep extension styling decoupled from core `RichTheme` and `RichDocumentView`**:
  * Built-in and third-party extensions inherit shared tokens from `theme.ui` and resolve optional typed overrides through `RichTheme::extension_theme::<T>()` (for example `EquationTheme`, `MermaidTheme`). Avoid adding extension-specific fields directly onto `RichTheme`.
  * Core view popovers expose optional renderer callbacks on `RichDocumentView` (`CompletionMenuRenderer`, `SmartChipPopoverRenderer`, `DropdownMenuRenderer`). Plugin-specific UI renderer overrides belong on each plugin's config struct (such as `EmojiConfig::picker_renderer`).
* **Separate view presentation from persisted `Document` data**: View-only typography overrides (`StyleSheet` overlays merged during layout) and layout-affecting chrome geometry (`BlockChromeMetrics`) must stay in pure Rust inside `src/model` and `src/layout`, invalidate `LayoutCache` when changed, and leave `Document.stylesheet` and CRDT sync state untouched.

## Testing & Build Strategy

* Always limit parallel Cargo jobs (for example, `cargo test --no-default-features -j 4`, `cargo check --all-targets -j 4`, `cargo check --all-targets --features gpui-fast -j 4`, `cargo build -j 4`).
* Before committing code changes, run `cargo fmt --all -- --check`, `cargo clippy --no-default-features --all-targets -j 4 -- -D warnings`, and `cargo clippy --all-targets -j 4 -- -D warnings`.
* Keep `src/model` and `src/layout` strictly free of `gpui-kit` imports so `cargo test --no-default-features -j 4` compiles and passes without GPUI.
* Be conservative when writing tests: create tests only for critical architectural invariants or essential safety contracts. Avoid trivial, redundant, or fixture-heavy tests.
* Use a headless browser against `crates/richmark/examples/docs_viewer_web/` for `gpui-rich` UI testing. Prefer the harness browser, falling back to installed headless Chromium.

## Git & Commit Rules

\- Name branches and git commits by feature rather than phase numbers or worktree names
