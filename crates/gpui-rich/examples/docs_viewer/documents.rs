use super::extensions::{CalloutBlockSpec, CalloutData, StatusBadgeData, StatusBadgeSpec};
use gpui_kit::ImageFormat;
use gpui_rich::gpui::asset::MemoryAssetProvider;
use gpui_rich::model::block::{
    ColumnSpec, EditableSlotLayout, ListId, ListKind, NumberStyle, TableBlock, TableBorderStyle,
    TableCell, TableRow,
};
use gpui_rich::model::extensions::equation::{
    EquationBlockData, EquationBlockSpec, InlineEquationData, InlineEquationSpec,
};
use gpui_rich::model::extensions::mermaid::{MermaidData, MermaidSpec};
use gpui_rich::model::inline::{ChipKind, ImageAssetId, InlineVAlign};
use gpui_rich::model::source::SourceBuffer;
use gpui_rich::model::style::{
    BaselineShift, BlockWidth, FontWeight, RgbaColor, StyleId, TextAlign, UnderlineKind,
};
use gpui_rich::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentPreset {
    RichShowcase,
    MarkdownSource,
    Blank,
}

impl DocumentPreset {
    pub const ALL: [Self; 3] = [Self::RichShowcase, Self::MarkdownSource, Self::Blank];

    pub const fn id(self) -> &'static str {
        match self {
            Self::RichShowcase => "preset-rich",
            Self::MarkdownSource => "preset-source",
            Self::Blank => "preset-blank",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::RichShowcase => "Rich Showcase",
            Self::MarkdownSource => "Markdown Source",
            Self::Blank => "Blank",
        }
    }
}

const SAMPLE_DIAGRAM_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="72" viewBox="0 0 320 72">
  <defs>
    <linearGradient id="accent" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#0b57d0"/>
      <stop offset="100%" stop-color="#1a73e8"/>
    </linearGradient>
  </defs>
  <rect x="2" y="2" width="316" height="68" rx="12" fill="#eef4ff" stroke="#8ab4f8" stroke-width="2"/>
  <rect x="16" y="16" width="84" height="40" rx="8" fill="url(#accent)"/>
  <rect x="122" y="16" width="84" height="40" rx="8" fill="#188038"/>
  <rect x="228" y="16" width="76" height="40" rx="8" fill="#8430ce"/>
  <path d="M100 36 L122 36 M206 36 L228 36" stroke="#1f2328" stroke-width="3" stroke-linecap="round"/>
</svg>"##;

pub fn register_sample_assets(assets: &MemoryAssetProvider) {
    if let Ok(asset_id) = ImageAssetId::new("asset://docs-viewer/diagram.svg") {
        assets.insert_encoded(asset_id, ImageFormat::Svg, SAMPLE_DIAGRAM_SVG.as_bytes());
    }
}

pub fn build_blank_document() -> Document {
    let mut document = Document::new();
    document.add_paragraph(InlineContent::empty(), BlockStyle::default());
    document
}

pub fn build_markdown_source_buffer() -> SourceBuffer {
    let source = "# Source-Backed Markdown\r\n\n\
Edits preserve **the original bytes**, including *inline formatting*, `code spans`, and CRLF/LF line endings.\n\n\
## Projected Rich Blocks\n\n\
Click any projected block to edit its raw Markdown source, or toggle **Show Syntax** in the header bar to inspect the full file.\n\n\
```rust\n\
pub fn greet(name: &str) -> String {\n\
    format!(\"Hello, {name}!\")\n\
}\n\
```\n\n\
| Feature | Behavior |\n\
| --- | --- |\n\
| Byte Preservation | Unedited spans stay byte-identical |\n\
| Block Projection | Tables and code blocks render richly |\n\
| Live Toggle | Switch between projected and raw syntax |\n\n\
> Tip: Switch to **Rich Showcase** or **Blank** in the header bar at any time.\n";

    SourceBuffer::new(source.into())
}

pub fn build_showcase_document() -> Document {
    let mut document = Document::new();

    document.add_paragraph(
        InlineContent::plain("GPUI Rich Text Editor"),
        BlockStyle::named(StyleId::TITLE),
    );
    document.add_paragraph(
        InlineContent::plain(
            "Non-paginated continuous document engine with mixed-baseline shaping, typed extensions, and source-backed Markdown.",
        ),
        BlockStyle::named(StyleId::SUBTITLE),
    );

    document.add_heading(
        1,
        InlineContent::plain("1. Mixed-Baseline Typography & Inline Objects"),
    );

    let mut mixed = InlineContent::empty();
    mixed.push_text("A single visual line aligns ", InlineStyle::default());
    mixed.push_text("11pt bold", InlineStyle::bold());
    mixed.push_text(", ", InlineStyle::default());
    mixed.push_text("italic", InlineStyle::italic());
    mixed.push_text(", and ", InlineStyle::default());
    mixed.push_text("serif", InlineStyle::default().with_font_family("serif"));
    mixed.push_text(" next to ", InlineStyle::default());
    mixed.push_text(
        "22pt display text",
        InlineStyle::default()
            .with_font_size(22.0)
            .with_weight(FontWeight::SEMIBOLD)
            .with_color(RgbaColor::rgb(0x0b, 0x57, 0xd0)),
    );
    mixed.push_text(", superscripts like E = mc", InlineStyle::default());
    mixed.push_text(
        "2",
        InlineStyle::default().with_baseline_shift(BaselineShift::Superscript),
    );
    mixed.push_text(", and subscripts like H", InlineStyle::default());
    mixed.push_text(
        "2",
        InlineStyle::default().with_baseline_shift(BaselineShift::Subscript),
    );
    mixed.push_text(
        "O on one shared typographic baseline.",
        InlineStyle::default(),
    );
    document.add_paragraph(mixed, BlockStyle::default());

    let mut chips = InlineContent::empty();
    chips.push_text(
        "Inline atomic embeds use U+FFFC sentinels: ",
        InlineStyle::default(),
    );
    chips.push_object(
        InlineObject::SmartChip {
            kind: ChipKind::Person,
            label: "@Alice Chen".into(),
            accent: None,
        },
        InlineStyle::default(),
    );
    chips.push_text(" scheduled ", InlineStyle::default());
    chips.push_object(
        InlineObject::SmartChip {
            kind: ChipKind::Date,
            label: "Nov 29, 2026".into(),
            accent: None,
        },
        InlineStyle::default(),
    );
    chips.push_text(" for ", InlineStyle::default());
    chips.push_object(
        InlineObject::SmartChip {
            kind: ChipKind::Document,
            label: "Editor Spec".into(),
            accent: None,
        },
        InlineStyle::default(),
    );
    chips.push_text(" with inline ", InlineStyle::default());
    chips.push_text("code_spans()", InlineStyle::code());
    chips.push_text(", ", InlineStyle::default());
    chips.push_text(
        "highlighted passages",
        InlineStyle::default().with_background(RgbaColor::rgba(0xff, 0xd4, 0x3b, 0x6b)),
    );
    chips.push_text(", ", InlineStyle::default());
    chips.push_text(
        "wavy spellcheck",
        InlineStyle::default()
            .with_underline(UnderlineKind::Wavy(RgbaColor::rgb(0xcf, 0x22, 0x2e))),
    );
    chips.push_text(", ", InlineStyle::default());
    chips.push_text(
        "strikethrough",
        InlineStyle::default().with_strikethrough(true),
    );
    chips.push_text(", ", InlineStyle::default());
    chips.push_text(
        "clickable links",
        InlineStyle::default().with_link("https://gpui.rs"),
    );
    chips.push_text(", and ", InlineStyle::default());
    chips.push_text(
        "internal doc URIs",
        InlineStyle::default().with_link("doc://architecture/overview"),
    );
    chips.push_object(
        InlineObject::FootnoteRef { index: 1 },
        InlineStyle::default(),
    );
    chips.push_text(".", InlineStyle::default());
    document.add_paragraph(chips, BlockStyle::default());

    let mut inline_img = InlineContent::empty();
    inline_img.push_text("Host-provided SVG: ", InlineStyle::default());
    if let Ok(asset_id) = ImageAssetId::new("asset://docs-viewer/diagram.svg") {
        inline_img.push_object(
            InlineObject::Image {
                asset_id,
                alt: "Diagram 160x36".into(),
                width_pt: 120.0,
                height_pt: 28.0,
                valign: InlineVAlign::Middle,
            },
            InlineStyle::default(),
        );
    }
    inline_img.push_text(" and bundled PNG: ", InlineStyle::default());
    if let Ok(asset_id) = ImageAssetId::new(concat!(
        "data:image/png;base64,",
        "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGO4ppLC0fAEAAlLAsu5bKHnAAAAAElFTkSuQmCC"
    )) {
        inline_img.push_object(
            InlineObject::Image {
                asset_id,
                alt: "Two-color swatch".into(),
                width_pt: 56.0,
                height_pt: 28.0,
                valign: InlineVAlign::Middle,
            },
            InlineStyle::default(),
        );
    }
    document.add_paragraph(inline_img, BlockStyle::default());

    document.add_heading(1, InlineContent::plain("2. Alignment, Lists & Code Blocks"));

    document.add_paragraph(
        InlineContent::plain(
            "Justified paragraphs distribute residual whitespace evenly across word gaps on every soft-wrapped line while keeping hit-testing and caret positions synchronized with painted glyphs. Switch to Editable mode to format text, use /slash commands, or toggle Debug Baselines.",
        ),
        BlockStyle::default().with_align(TextAlign::Justify),
    );
    document.add_paragraph(
        InlineContent::plain("Centered callout line"),
        BlockStyle::default().with_align(TextAlign::Center),
    );
    document.add_paragraph(
        InlineContent::plain("Right-aligned attribution"),
        BlockStyle::default().with_align(TextAlign::Right),
    );

    let bullet_list = ListId(1);
    document.add_list_item(
        bullet_list,
        ListKind::Bullet,
        0,
        None,
        InlineContent::plain("Fenwick tree HeightIndex provides O(log N) viewport queries."),
    );
    document.add_list_item(
        bullet_list,
        ListKind::Bullet,
        1,
        None,
        InlineContent::plain(
            "Click the triangle chevron next to any heading to collapse or expand its section.",
        ),
    );

    let ordered_list = ListId(2);
    document.add_list_item(
        ordered_list,
        ListKind::Ordered(NumberStyle::Decimal),
        0,
        None,
        InlineContent::plain(
            "Pure-Rust document model with reversible transactions and undo/redo.",
        ),
    );
    document.add_list_item(
        ordered_list,
        ListKind::Ordered(NumberStyle::Decimal),
        0,
        None,
        InlineContent::plain("Pure-Rust layout engine tested headlessly via MockShaper."),
    );

    document.add_list_item(
        ListId(3),
        ListKind::Checklist,
        0,
        Some(true),
        InlineContent::plain(
            "6-layer virtualized GPUI renderer with BiDi, selection, and clipboard.",
        ),
    );
    document.add_list_item(
        ListId(3),
        ListKind::Checklist,
        0,
        Some(true),
        InlineContent::plain(
            "Rich editing, formatting toolbar, input rules, completions, and extensions.",
        ),
    );
    document.add_list_item(
        ListId(3),
        ListKind::Checklist,
        0,
        Some(false),
        InlineContent::plain(
            "Try clicking checkboxes in Editable mode, resizing images, or switching to Markdown Source.",
        ),
    );

    let mut bidi_sample = InlineContent::empty();
    bidi_sample.push_text(
        "Unicode BiDi (UAX #9) splits runs and reorders mixed scripts inline: ",
        InlineStyle::default(),
    );
    bidi_sample.push_text("שלום עולם", InlineStyle::bold());
    bidi_sample.push_text(" and ", InlineStyle::default());
    bidi_sample.push_text("مرحبا بالعالم", InlineStyle::italic());
    bidi_sample.push_text(" alongside English prose.", InlineStyle::default());
    document.add_paragraph(bidi_sample, BlockStyle::default());

    let mut ext_intro = InlineContent::empty();
    ext_intro.push_text(
        "Typed inline extensions render hosted GPUI widgets inline ",
        InlineStyle::default(),
    );
    ext_intro.push_object(
        InlineObject::custom::<StatusBadgeSpec>(StatusBadgeData {
            label: "TYPED EXTENSIONS".into(),
        }),
        InlineStyle::default(),
    );
    ext_intro.push_text(
        " alongside editable custom container blocks:",
        InlineStyle::default(),
    );
    document.add_paragraph(ext_intro, BlockStyle::default());

    let mut title = InlineContent::empty();
    title.push_text("Editable card title", InlineStyle::bold());
    let callout_title = BlockNode::new(
        document.alloc_block_id(),
        BlockKind::paragraph(title),
        BlockStyle::default(),
    );
    let callout_body = BlockNode::new(
        document.alloc_block_id(),
        BlockKind::paragraph(InlineContent::plain(
            "This body and the title are native text slots. Select across them, or press Enter to add a line inside the active slot.",
        )),
        BlockStyle::default(),
    );
    if let Some(kind) = BlockKind::slotted_container::<CalloutBlockSpec>(
        CalloutData {
            title: "EDITABLE CARD".into(),
        },
        EditableSlotLayout::SideBySide,
        vec![
            ("title".into(), callout_title),
            ("body".into(), callout_body),
        ],
    ) {
        let card = BlockNode::new(document.alloc_block_id(), kind, BlockStyle::default());
        document.push_block(card);
    } else {
        eprintln!("docs_viewer: invalid editable card slots");
    }

    document.add_leaf_block::<MermaidSpec>(
        MermaidData::new(
            "flowchart LR\n    Doc[Document Tree] --> Flow[FlowLayout]\n    Flow --> Cache[Two-Tier SVG Cache]\n    Cache --> Canvas[GPUI Layer 4 Paint]",
        )
        .with_caption("Built-in Mermaid diagram extension (click a label to edit directly, or switch to Split / Source)"),
    );

    let mut math_prose = InlineContent::empty();
    math_prose.push_text(
        "Built-in LaTeX equations powered by RaTeX align inline formulas such as ",
        InlineStyle::default(),
    );
    math_prose.push_object(
        InlineObject::custom::<InlineEquationSpec>(InlineEquationData::new(r"e^{i\pi} + 1 = 0")),
        InlineStyle::default(),
    );
    math_prose.push_text(" and ", InlineStyle::default());
    math_prose.push_object(
        InlineObject::custom::<InlineEquationSpec>(InlineEquationData::new(r"\frac{a}{b + c_i}")),
        InlineStyle::default(),
    );
    math_prose.push_text(
        " directly on the prose baseline (click any equation to edit, or type $...$ / $$ ):",
        InlineStyle::default(),
    );
    document.add_paragraph(math_prose, BlockStyle::default());

    document.add_leaf_block::<EquationBlockSpec>(
        EquationBlockData::new(
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}, \qquad \sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}",
        )
        .with_numbering("1"),
    );

    let quote_child = BlockNode::new(
        document.alloc_block_id(),
        BlockKind::paragraph(InlineContent::plain(
            "Click and drag across paragraphs to select text, double-click a word, or press Ctrl+C / Cmd+C to copy rich HTML and plain text.",
        )),
        BlockStyle::default(),
    );
    document.add_blockquote(vec![quote_child]);

    document.add_code_block(
        Some("rust".into()),
        InlineContent::plain(
            "pub trait TextShaper {\n    type Backend: GlyphBackend;\n    fn shape_segment(&mut self, text: &str, font_size_px: f32, runs: &[ShaperRunSpec]) -> ShapedSegment<Self::Backend>;\n}",
        ),
    );

    document.add_horizontal_rule();

    document.add_heading(1, InlineContent::plain("3. Wide Breakout Recursive Table"));

    let table_id = document.alloc_block_id();
    let make_cell = |doc: &mut Document, text: &str, bold: bool| -> TableCell {
        let cell_id = doc.alloc_block_id();
        let para_id = doc.alloc_block_id();
        let mut content = InlineContent::empty();
        content.push_text(
            text,
            if bold {
                InlineStyle::bold()
            } else {
                InlineStyle::default()
            },
        );
        let para = BlockNode::new(
            para_id,
            BlockKind::paragraph(content),
            BlockStyle::default(),
        );
        TableCell::simple(cell_id, vec![para])
    };

    let rows = vec![
        TableRow {
            is_header: true,
            cells: vec![
                make_cell(&mut document, "Layer", true),
                make_cell(&mut document, "Responsibility", true),
                make_cell(&mut document, "GPUI Dependency", true),
            ],
        },
        TableRow {
            is_header: false,
            cells: vec![
                make_cell(&mut document, "model", false),
                make_cell(
                    &mut document,
                    "Block tree, normalized inline spans, U+FFFC embeds, DocPos, Transactions, SourceBuffer",
                    false,
                ),
                make_cell(&mut document, "None (pure Rust)", false),
            ],
        },
        TableRow {
            is_header: false,
            cells: vec![
                make_cell(&mut document, "layout", false),
                make_cell(
                    &mut document,
                    "Mixed-size line composer, UAX #14 wrapping, Fenwick HeightIndex, hit-testing",
                    false,
                ),
                make_cell(&mut document, "None (TextShaper trait)", false),
            ],
        },
        TableRow {
            is_header: false,
            cells: vec![
                make_cell(&mut document, "gpui", false),
                make_cell(
                    &mut document,
                    "GpuiShaper, 6-layer RichDocumentElement, zoom, overlays, completions, extensions",
                    false,
                ),
                make_cell(&mut document, "gpui-kit 0.10", false),
            ],
        },
    ];

    let table_block = TableBlock {
        columns: vec![
            ColumnSpec::Ratio(1.0),
            ColumnSpec::Ratio(2.6),
            ColumnSpec::Ratio(1.2),
        ],
        rows,
        column_kinds: Default::default(),
        border_style: TableBorderStyle::default(),
    };
    document.push_block(
        BlockNode::new(
            table_id,
            BlockKind::table(table_block),
            BlockStyle::default(),
        )
        .with_width_mode(BlockWidth::Wide),
    );

    document
}
