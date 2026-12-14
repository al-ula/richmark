//! Built-in GPUI Mermaid diagram extension implementing [`ExtensionPlugin`] and
//! [`BlockRenderer`] for [`MermaidSpec`] with two-tier async SVG compilation and rasterization,
//! stale-while-revalidate zooming, host-supplied font rendering, live split editing, and direct
//! in-place diagram text editing.

mod editor;

use self::editor::{MermaidLabelEditor, MermaidSourceEditor};
use crate::gpui::completion::CompletionDetail;
use crate::gpui::extension::{
    BlockRenderContext, BlockRenderer, CustomRenderOutput, EditCommandContext, ExtensionPlugin,
    ExtensionRegistrationError, ReadCommandOutcome,
};
use crate::gpui::shaper::hsla_to_rgba;
use crate::gpui::slash::{SlashCommandSpec, SlashPlacement, SlashSubcommandSpec};
use crate::gpui::theme::RichTheme;
use crate::gpui::view::RichDocumentView;
use crate::layout::geometry::{Size, pt_to_px};
use crate::model::block::{BlockId, BlockKind, BlockNode, BlockSpec, block_shape};
use crate::model::command::InteractionPolicy;
use crate::model::extensions::mermaid::{
    FlowchartSpec, InsertFlowchartDiagram, InsertMermaidDiagram, MermaidBackend,
    MermaidBlockStatus, MermaidBlockStatusQuery, MermaidData, MermaidRenderError,
    MermaidRenderStatus, MermaidSpec, MermaidSvgLabel, MermaidThemePalette, MermaidViewMode,
    SetMermaidCaption, SetMermaidViewMode, SvgViewBox, ToggleMermaidViewMode, UpdateMermaidSource,
    extract_svg_labels, find_editable_mermaid_label, hash_mermaid_source,
};
use crate::model::selection::DocumentSelection;
use crate::model::style::BlockStyle;
use crate::model::transaction::{HistoryMergeGroup, Step, Transaction};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, AppContext, AssetSource, AsyncApp, ClipboardItem, Context, Corners, DevicePixels, Entity,
    FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent, ParentElement,
    ParsedSvg, RenderImage, Size as GpuiSize, Styled, SvgRenderer, SvgSize, Task, WeakEntity,
    Window, canvas, div, px,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const CARD_HEADER_HEIGHT_PT: f32 = 32.0;
const CARD_HEADER_INSET_PT: f32 = 8.0;
const CARD_HEADER_CONTROL_HEIGHT_PT: f32 = 16.0;
const CARD_PAD_X_PT: f32 = 12.0;
const CARD_PAD_TOP_PT: f32 = 10.0;
const CARD_PAD_BOTTOM_PT: f32 = 10.0;
const CAPTION_HEIGHT_PT: f32 = 20.0;
const PLACEHOLDER_BODY_HEIGHT_PT: f32 = 160.0;
const ERROR_BODY_HEIGHT_PT: f32 = 112.0;
const EDITOR_LINE_HEIGHT_PT: f32 = 19.5;
const EDITOR_VERT_PADDING_PT: f32 = 18.0;
const SPLIT_MIN_SIDE_BY_SIDE_WIDTH_PT: f32 = 360.0;
const SPLIT_MIN_BODY_HEIGHT_PT: f32 = 180.0;
const SPLIT_DIVIDER_HIT_PT: f32 = 7.0;
const DEFAULT_SPLIT_RATIO: f32 = 0.5;
const MIN_SPLIT_RATIO: f32 = 0.25;
const MAX_SPLIT_RATIO: f32 = 0.75;
const DEFAULT_MAX_HEIGHT_PT: f32 = 480.0;
const DEFAULT_CACHE_CAPACITY: usize = 64;
const COPY_FEEDBACK_DURATION: Duration = Duration::from_millis(1400);
const LIVE_COMPILE_DEBOUNCE: Duration = Duration::from_millis(120);

/// Optional typed theme override for [`MermaidExtension`] attached via
/// [`RichTheme::with_extension_theme`] or [`RichTheme::set_extension_theme`].
#[derive(Clone, Debug, PartialEq)]
pub struct MermaidTheme {
    /// Color palette passed into the Mermaid diagram compiler.
    pub palette: MermaidThemePalette,
    /// Outer Mermaid card background fill.
    pub card_background: Hsla,
    /// Outer Mermaid card border stroke.
    pub card_border: Hsla,
    /// Background wash behind the rendered diagram stage in split mode.
    pub stage_background: Hsla,
}

impl MermaidTheme {
    /// Returns any attached [`MermaidTheme`] on `theme`, falling back to [`Self::from_rich_theme`].
    pub fn resolve(theme: &RichTheme) -> Self {
        if let Some(custom) = theme.extension_theme::<Self>() {
            return custom.clone();
        }
        Self::from_rich_theme(theme)
    }

    /// Builds default Mermaid styling tokens from `theme`'s UI and canvas domains.
    pub fn from_rich_theme(theme: &RichTheme) -> Self {
        let surface_color = if theme.canvas.surface_background.a > 0.0 {
            theme.canvas.surface_background
        } else {
            theme.ui.popover_background
        };
        Self {
            palette: MermaidThemePalette {
                dark: theme.is_dark(),
                background: hsla_to_rgba(theme.ui.card_background),
                surface: hsla_to_rgba(surface_color),
                text: hsla_to_rgba(theme.canvas.text),
                muted_text: hsla_to_rgba(theme.canvas.muted_text),
                border: hsla_to_rgba(theme.ui.card_border),
                accent: hsla_to_rgba(theme.canvas.accent),
            },
            card_background: theme.ui.card_background,
            card_border: theme.ui.card_border,
            stage_background: surface_color.alpha(0.35),
        }
    }
}

/// Configuration options for [`MermaidExtension`].
#[derive(Clone)]
pub struct MermaidConfig {
    /// Optional host-supplied [`AssetSource`] used by GPUI's [`SvgRenderer`] for SVG font loading.
    ///
    /// When `None`, the extension uses `cx.svg_renderer()` backed by the application's configured
    /// [`AssetSource`].
    pub asset_source: Option<Arc<dyn AssetSource>>,
    /// Default maximum height (in typographic points) for rendered diagram bodies when a block
    /// does not specify `MermaidData::max_height_pt`.
    pub default_max_height_pt: f32,
    /// Maximum number of entries retained in each tier of the LRU compile and raster caches.
    pub cache_capacity: usize,
    /// Registers a built-in `/mermaid` slash-completion item when installing [`MermaidExtension`].
    pub register_slash_completion: bool,
}

impl Default for MermaidConfig {
    fn default() -> Self {
        Self {
            asset_source: None,
            default_max_height_pt: DEFAULT_MAX_HEIGHT_PT,
            cache_capacity: DEFAULT_CACHE_CAPACITY,
            register_slash_completion: true,
        }
    }
}

impl MermaidConfig {
    /// Creates a [`MermaidConfig`] with default sizing and cache capacity.
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the [`AssetSource`] used to construct GPUI's [`SvgRenderer`].
    pub fn with_asset_source(mut self, asset_source: Arc<dyn AssetSource>) -> Self {
        self.asset_source = Some(asset_source);
        self
    }

    /// Sets the default maximum diagram body height in typographic points.
    pub fn with_default_max_height_pt(mut self, max_height_pt: f32) -> Self {
        self.default_max_height_pt = max_height_pt.max(64.0);
        self
    }

    /// Sets the per-tier LRU cache capacity.
    pub fn with_cache_capacity(mut self, cache_capacity: usize) -> Self {
        self.cache_capacity = cache_capacity.max(4);
        self
    }

    /// Enables or disables automatic `/mermaid` slash completion registration.
    pub const fn with_slash_completion(mut self, enabled: bool) -> Self {
        self.register_slash_completion = enabled;
        self
    }
}

/// Built-in Mermaid diagram [`ExtensionPlugin`] registering [`MermaidSpec`] rendering, editing
/// commands, view-mode toggles, and status queries onto a [`RichDocumentView`].
pub struct MermaidExtension {
    backend: Arc<dyn MermaidBackend>,
    flowchart_backend: Option<Arc<dyn MermaidBackend>>,
    config: MermaidConfig,
}

impl MermaidExtension {
    /// Creates a built-in [`MermaidExtension`] using [`crate::model::extensions::mermaid::BuiltInMermaidBackend`].
    #[cfg(feature = "mermaid")]
    pub fn builtin() -> Self {
        Self::with_backend(crate::model::extensions::mermaid::BuiltInMermaidBackend::new())
    }

    /// Creates a [`MermaidExtension`] backed by a custom [`MermaidBackend`].
    pub fn with_backend(backend: impl MermaidBackend) -> Self {
        Self {
            backend: Arc::new(backend),
            flowchart_backend: None,
            config: MermaidConfig::default(),
        }
    }

    /// Creates a [`MermaidExtension`] from a shared [`MermaidBackend`] trait object.
    pub fn with_shared_backend(backend: Arc<dyn MermaidBackend>) -> Self {
        Self {
            backend,
            flowchart_backend: None,
            config: MermaidConfig::default(),
        }
    }

    /// Registers a separate Flowchart.js block renderer and insertion command.
    pub fn with_flowchart_backend(mut self, backend: impl MermaidBackend) -> Self {
        self.flowchart_backend = Some(Arc::new(backend));
        self
    }

    /// Applies custom [`MermaidConfig`] options.
    pub fn with_config(mut self, config: MermaidConfig) -> Self {
        self.config = config;
        self
    }
}

impl ExtensionPlugin for MermaidExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        cx: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        let svg_renderer = match &self.config.asset_source {
            Some(asset_source) => SvgRenderer::new(Arc::clone(asset_source)),
            None => cx.svg_renderer(),
        };
        let register_slash = self.config.register_slash_completion;
        let new_runtime = |backend| {
            Rc::new(RefCell::new(MermaidRuntimeState::new(
                backend,
                svg_renderer.clone(),
                self.config.clone(),
                cx.entity().downgrade(),
            )))
        };
        let states = DiagramRuntimes {
            mermaid: new_runtime(self.backend),
            flowchart: self.flowchart_backend.map(new_runtime),
        };
        view.register_block_renderer(
            MermaidBlockRenderer::<MermaidSpec>::new(Rc::clone(&states.mermaid)),
            cx,
        )?;
        if let Some(flowchart) = &states.flowchart {
            view.register_block_renderer(
                MermaidBlockRenderer::<FlowchartSpec>::new(Rc::clone(flowchart)),
                cx,
            )?;
            view.register_edit_command::<InsertFlowchartDiagram>(|command, context| {
                Some(insert_diagram(
                    BlockKind::leaf::<FlowchartSpec>(MermaidData::new(command.source.clone())),
                    context,
                ))
            })?;
        }

        view.register_edit_command::<InsertMermaidDiagram>(|command, context| {
            let mut data = MermaidData::new(command.source.clone());
            data.caption = command.caption.clone();
            Some(insert_diagram(
                BlockKind::leaf::<MermaidSpec>(data),
                context,
            ))
        })?;

        view.register_edit_command::<UpdateMermaidSource>(|command, context| {
            let block = context.document().find_block(command.block_id)?;
            let is_flowchart = block.kind.semantic_kind() == FlowchartSpec::KIND;
            let mut data = read_diagram_data(&block.kind)?.into_owned();
            if data.source == command.source {
                return None;
            }
            data.source = command.source.clone();
            context.set_history_group(HistoryMergeGroup::Typing {
                block_id: command.block_id,
            });
            let step = if is_flowchart {
                Step::update_block_data::<FlowchartSpec>(command.block_id, data)
            } else {
                Step::update_block_data::<MermaidSpec>(command.block_id, data)
            };
            Some(Transaction::new(vec![step]))
        })?;

        view.register_edit_command::<SetMermaidCaption>(|command, context| {
            let block = context.document().find_block(command.block_id)?;
            let mut data = block.kind.read_data::<MermaidSpec>().ok()?.into_owned();
            if data.caption == command.caption {
                return None;
            }
            data.caption = command.caption.clone();
            Some(Transaction::new(vec![
                Step::update_block_data::<MermaidSpec>(command.block_id, data),
            ]))
        })?;

        let set_mode_state = states.clone();
        view.register_read_command::<SetMermaidViewMode>(move |command, context| {
            let Some(block) = context.document().find_block(command.block_id) else {
                return ReadCommandOutcome::NoOp;
            };
            let Some(state) = set_mode_state.for_block(&block.kind) else {
                return ReadCommandOutcome::NoOp;
            };
            let mut runtime = state.borrow_mut();
            let current = runtime.view_mode(command.block_id);
            if current == command.mode {
                return ReadCommandOutcome::NoOp;
            }
            runtime.set_view_mode(command.block_id, command.mode);
            context.invalidate_block_layout(command.block_id);
            ReadCommandOutcome::Executed
        })?;

        let toggle_mode_state = states.clone();
        view.register_read_command::<ToggleMermaidViewMode>(move |command, context| {
            let Some(block) = context.document().find_block(command.block_id) else {
                return ReadCommandOutcome::NoOp;
            };
            let Some(state) = toggle_mode_state.for_block(&block.kind) else {
                return ReadCommandOutcome::NoOp;
            };
            let mut runtime = state.borrow_mut();
            let next = match runtime.view_mode(command.block_id) {
                MermaidViewMode::Diagram => MermaidViewMode::Source,
                MermaidViewMode::Split | MermaidViewMode::Source => MermaidViewMode::Diagram,
            };
            runtime.set_view_mode(command.block_id, next);
            context.invalidate_block_layout(command.block_id);
            ReadCommandOutcome::Executed
        })?;

        view.register_query::<MermaidBlockStatusQuery>(move |query, context| {
            let block = context.document().find_block(query.block_id)?;
            let data = read_diagram_data(&block.kind)?;
            let runtime = states.for_block(&block.kind)?.borrow();
            Some(runtime.block_status(query.block_id, &data.source))
        })?;

        if register_slash {
            view.register_slash_command(mermaid_slash_command())?;
        }

        Ok(())
    }
}

#[derive(Clone)]
struct DiagramRuntimes {
    mermaid: Rc<RefCell<MermaidRuntimeState>>,
    flowchart: Option<Rc<RefCell<MermaidRuntimeState>>>,
}

impl DiagramRuntimes {
    fn for_block(&self, kind: &BlockKind) -> Option<&RefCell<MermaidRuntimeState>> {
        match kind.semantic_kind() {
            MermaidSpec::KIND => Some(&self.mermaid),
            FlowchartSpec::KIND => self.flowchart.as_deref(),
            _ => None,
        }
    }
}

fn read_diagram_data(kind: &BlockKind) -> Option<std::borrow::Cow<'_, MermaidData>> {
    match kind.semantic_kind() {
        MermaidSpec::KIND => kind.read_data::<MermaidSpec>().ok(),
        FlowchartSpec::KIND => kind.read_data::<FlowchartSpec>().ok(),
        _ => None,
    }
}

fn insert_diagram(kind: BlockKind, context: &mut EditCommandContext<'_>) -> Transaction {
    let block = BlockNode::new(
        context.reserve_block_id(),
        kind,
        BlockStyle {
            space_before_pt: Some(8.0),
            space_after_pt: Some(10.0),
            ..BlockStyle::default()
        },
    );
    let document = context.document();
    let index = context
        .selection()
        .and_then(|selection| match selection {
            DocumentSelection::Text { focus, .. } => focus.top_level_block_id(),
            DocumentSelection::TableCells { table_id, .. } => Some(*table_id),
        })
        .and_then(|id| document.blocks.iter().position(|block| block.id == id))
        .map_or(document.blocks.len(), |index| index + 1);
    Transaction::new(vec![Step::InsertBlock { index, block }])
}

fn mermaid_template_subcommand(
    name: &'static str,
    aliases: &[&'static str],
    label: &'static str,
    description: &'static str,
    keywords: &[&'static str],
    template: &'static str,
) -> SlashSubcommandSpec {
    SlashSubcommandSpec::command(
        name,
        label,
        description,
        crate::model::command::RichCommand::extension(InsertMermaidDiagram::new(template)),
    )
    .with_aliases(aliases.iter().copied())
    .with_keywords(keywords.iter().copied())
    .with_badge("mermaid")
    .promoted(true)
    .with_detail(CompletionDetail::new(label, description).with_preview(template))
}

fn mermaid_slash_command() -> SlashCommandSpec {
    const FLOWCHART: &str = "flowchart LR\n    Start[Start] --> Done[Done]";
    const SEQUENCE: &str =
        "sequenceDiagram\n    Alice->>Bob: Hello Bob\n    Bob-->>Alice: Hi Alice";
    const STATE: &str =
        "stateDiagram-v2\n    [*] --> Idle\n    Idle --> Active: start\n    Active --> [*]";
    const CLASS: &str =
        "classDiagram\n    class Document {\n        +String title\n        +render()\n    }";
    const ER: &str = "erDiagram\n    USER ||--o{ DOCUMENT : owns";
    const GANTT: &str = "gantt\n    title Project Plan\n    section Build\n    Design :a1, 2026-01-01, 5d\n    Implement :after a1, 10d";
    const PIE: &str =
        "pie title Distribution\n    \"Core\" : 60\n    \"Extensions\" : 25\n    \"Docs\" : 15";

    SlashCommandSpec::command(
        "mermaid",
        "Mermaid Diagram",
        "Insert an interactive Mermaid diagram",
        crate::model::command::RichCommand::extension(InsertMermaidDiagram::new(FLOWCHART)),
    )
    .with_aliases(["mmd"])
    .with_keywords([
        "diagram",
        "flowchart",
        "sequence",
        "state",
        "class",
        "gantt",
        "er",
        "pie",
        "chart",
        "graph",
    ])
    .with_badge("diagram")
    .with_category("Media")
    .with_placement(SlashPlacement::BlockInsert)
    .with_detail(
        CompletionDetail::new(
            "Mermaid Diagram",
            "Inserts a live-editable Mermaid diagram. Press Tab to choose a diagram type.",
        )
        .with_preview(FLOWCHART),
    )
    .with_subcommands(vec![
        mermaid_template_subcommand(
            "flowchart",
            &["flow"],
            "Mermaid: Flowchart",
            "Directed node-and-edge flowchart diagram",
            &["flowchart", "flow", "diagram", "graph", "chart"],
            FLOWCHART,
        ),
        mermaid_template_subcommand(
            "sequence",
            &["seq"],
            "Mermaid: Sequence",
            "Participant message sequence diagram",
            &["sequence", "uml", "actors", "interaction"],
            SEQUENCE,
        ),
        mermaid_template_subcommand(
            "state",
            &["fsm"],
            "Mermaid: State",
            "State machine transition diagram",
            &["state", "machine", "fsm"],
            STATE,
        ),
        mermaid_template_subcommand(
            "class",
            &[],
            "Mermaid: Class",
            "UML class structure diagram",
            &["class", "uml", "oop"],
            CLASS,
        ),
        mermaid_template_subcommand(
            "er",
            &["erd"],
            "Mermaid: Entity Relationship",
            "Database entity-relationship diagram",
            &["er", "erd", "entity", "database", "schema"],
            ER,
        ),
        mermaid_template_subcommand(
            "gantt",
            &[],
            "Mermaid: Gantt",
            "Timeline and schedule chart",
            &["gantt", "timeline", "schedule", "roadmap"],
            GANTT,
        ),
        mermaid_template_subcommand(
            "pie",
            &[],
            "Mermaid: Pie Chart",
            "Proportional pie chart",
            &["pie", "chart", "percentage"],
            PIE,
        ),
    ])
}

impl RichDocumentView {
    /// Installs the built-in Mermaid diagram extension with default configuration.
    #[cfg(feature = "mermaid")]
    pub fn install_mermaid(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.install_extension(MermaidExtension::builtin(), cx)
    }

    /// Installs a configured [`MermaidExtension`] onto this view.
    pub fn install_mermaid_with(
        &mut self,
        extension: MermaidExtension,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.install_extension(extension, cx)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CompileKey {
    source_hash: u64,
    theme_hash: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RasterKey {
    source_hash: u64,
    theme_hash: u64,
    target_width_dev: u32,
    target_height_dev: u32,
}

enum CompiledDiagram {
    Ready {
        intrinsic_width: f32,
        intrinsic_height: f32,
        view_box: SvgViewBox,
        labels: Vec<MermaidSvgLabel>,
        parsed_svg: Arc<ParsedSvg>,
    },
    Error(MermaidRenderError),
}

mod runtime;
use runtime::{
    ActiveLabelEdit, BackgroundRenderOutcome, LastValidDiagram, MermaidBlockRenderer,
    MermaidRuntimeState, PremeasuredDiagram, SplitDragState, measure_block_size,
    measure_source_body_height, schedule_diagram_premeasurement,
};

mod block_renderer;
use block_renderer::DiagramVisual;

mod background_rendering;
use background_rendering::style_header_button;

mod header;
use header::build_header_bar;

mod diagram_body;
use diagram_body::{
    build_diagram_body, escape_html, fit_diagram_size, palette_from_rich_theme, quantize_device_px,
};
