//! Built-in GPUI LaTeX equation extension implementing [`ExtensionPlugin`], [`BlockRenderer`]
//! (for [`EquationBlockSpec`]), and [`InlineRenderer`] (for [`InlineEquationSpec`]) with two-tier
//! async SVG compilation and rasterization, stale-while-revalidate zooming, exact TeX baseline
//! depth alignment, in-place block editing, and Layer A anchored popover editing for inline math.

mod editor;

use self::editor::{EquationBlockSourceEditor, InlineEquationPopoverEditor};
use crate::gpui::completion::{CompletionAccept, CompletionDetail};
use crate::gpui::extension::{
    BlockRenderContext, BlockRenderer, CustomRenderOutput, ExtensionPlugin,
    ExtensionRegistrationError, InlineMeasureContext, InlineRenderContext, InlineRenderer,
    ReadCommandOutcome,
};
use crate::gpui::overlay::{
    OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayPlacement, OverlaySpec, OverlayZLayer,
};
use crate::gpui::shaper::hsla_to_rgba;
use crate::gpui::slash::{SlashArgSpec, SlashCommandSpec, SlashPlacement, SlashSubcommandSpec};
use crate::gpui::theme::RichTheme;
use crate::gpui::view::{
    InputRule, InputRuleContext, InputRuleFeature, InputRuleMatch, RichDocumentEvent,
    RichDocumentView, is_escaped,
};
use crate::layout::geometry::{Size, pt_to_px};
use crate::layout::shaper::InlineBoxMetrics;
use crate::model::block::{BlockId, BlockKind, BlockNode};
use crate::model::command::{CommandOutcome, ExtensionCommand, InteractionPolicy, RichCommand};
use crate::model::extensions::equation::{
    CloseInlineEquationEditor, EquationBackend, EquationBlockData, EquationBlockSpec,
    EquationBlockStatus, EquationBlockStatusQuery, EquationDisplayMode, EquationRenderError,
    EquationRenderOptions, EquationRenderStatus, EquationViewMode, InlineEquationData,
    InlineEquationSpec, InsertEquationBlock, InsertInlineEquation, OpenInlineEquationEditor,
    SetEquationNumbering, SetEquationViewMode, ToggleEquationViewMode, UpdateEquationBlock,
    UpdateInlineEquation, hash_equation_source,
};
use crate::model::inline::{InlineContent, InlineObject, InlineObjectId, OBJECT_REPLACEMENT_CHAR};
use crate::model::selection::DocumentSelection;
use crate::model::style::{BlockStyle, InlineStyle, RgbaColor};
use crate::model::transaction::{HistoryMergeGroup, Step, Transaction};
use gpui_kit::{
    AnyElement, App, AppContext, AssetSource, AsyncApp, ClipboardItem, Context, Corners,
    DevicePixels, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, ParsedSvg, RenderImage, Size as GpuiSize, Styled, SvgRenderer, SvgSize, Task,
    WeakEntity, Window, canvas, div, px,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Layer A overlay identifier for the anchored inline equation popover editor.
pub const INLINE_EQUATION_EDITOR_OVERLAY_ID: &str = "gpui_rich.equation.inline_editor";

const DEFAULT_BLOCK_FONT_SIZE_PT: f32 = 13.5;
const DEFAULT_CACHE_CAPACITY: usize = 128;
const BLOCK_HEADER_HEIGHT_PT: f32 = 32.0;
const BLOCK_HEADER_INSET_PT: f32 = 8.0;
const BLOCK_HEADER_CONTROL_HEIGHT_PT: f32 = 16.0;
const BLOCK_PAD_X_PT: f32 = 12.0;
const BLOCK_PAD_Y_PT: f32 = 10.0;
const BLOCK_NUMBERING_GUTTER_PT: f32 = 44.0;
const BLOCK_PLACEHOLDER_HEIGHT_PT: f32 = 42.0;
const BLOCK_ERROR_HEIGHT_PT: f32 = 46.0;
const BLOCK_EDITOR_LINE_HEIGHT_PT: f32 = 18.0;
const BLOCK_EDITOR_VERT_PAD_PT: f32 = 14.0;
const INLINE_PAD_X_PT: f32 = 2.0;
const COPY_FEEDBACK_DURATION: Duration = Duration::from_millis(1400);
const LIVE_COMPILE_DEBOUNCE: Duration = Duration::from_millis(90);

/// Optional typed theme override for [`EquationExtension`] attached via
/// [`RichTheme::with_extension_theme`] or [`RichTheme::set_extension_theme`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EquationTheme {
    /// Ink color used when compiling display equations.
    pub ink_color: Hsla,
    /// Card container background used while editing a display equation block.
    pub card_background: Hsla,
    /// Card container border used while editing a display equation block.
    pub card_border: Hsla,
    /// Preview pane background inside the display equation edit card.
    pub preview_background: Hsla,
    /// Hover wash applied to rendered display equation blocks.
    pub rendered_hover_background: Hsla,
    /// Background wash applied to an inline equation pill while its editor popover is open.
    pub inline_active_background: Hsla,
    /// Border stroke applied to an inline equation pill while its editor popover is open.
    pub inline_active_border: Hsla,
    /// Hover wash applied to editable inline equation pills.
    pub inline_hover_background: Hsla,
}

impl EquationTheme {
    /// Derives default equation styling from `theme` (or returns any attached [`EquationTheme`]).
    pub fn resolve(theme: &RichTheme) -> Self {
        if let Some(custom) = theme.extension_theme::<Self>() {
            return *custom;
        }
        Self::from_rich_theme(theme)
    }

    /// Builds default equation tokens from `theme`'s canvas and UI domains.
    pub fn from_rich_theme(theme: &RichTheme) -> Self {
        let preview_background = if theme.canvas.surface_background.a > 0.0 {
            theme.canvas.surface_background
        } else {
            theme.ui.popover_background
        };
        Self {
            ink_color: theme.canvas.text,
            card_background: theme.ui.card_background,
            card_border: theme.ui.focus_ring.alpha(0.65),
            preview_background,
            rendered_hover_background: theme.ui.item_hover_background,
            inline_active_background: theme.ui.control_active_background,
            inline_active_border: theme.ui.focus_ring.alpha(0.65),
            inline_hover_background: theme.ui.item_hover_background,
        }
    }
}

/// Configuration options for [`EquationExtension`].
#[derive(Clone)]
pub struct EquationConfig {
    /// Optional host-supplied [`AssetSource`] used by GPUI's [`SvgRenderer`].
    ///
    /// When `None`, the extension uses `cx.svg_renderer()`.
    pub asset_source: Option<Arc<dyn AssetSource>>,
    /// Default base font size (in typographic points) for display equation blocks when
    /// [`EquationBlockData::font_size_pt`] is `None`.
    pub default_block_font_size_pt: f32,
    /// Maximum number of entries retained in each tier of the LRU compile and raster caches.
    pub cache_capacity: usize,
    /// Registers built-in `/equation` and `/math` slash completion items when installing.
    pub register_slash_completion: bool,
}

impl Default for EquationConfig {
    fn default() -> Self {
        Self {
            asset_source: None,
            default_block_font_size_pt: DEFAULT_BLOCK_FONT_SIZE_PT,
            cache_capacity: DEFAULT_CACHE_CAPACITY,
            register_slash_completion: true,
        }
    }
}

impl EquationConfig {
    /// Creates an [`EquationConfig`] with default sizing and cache capacity.
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the [`AssetSource`] used to construct GPUI's [`SvgRenderer`].
    pub fn with_asset_source(mut self, asset_source: Arc<dyn AssetSource>) -> Self {
        self.asset_source = Some(asset_source);
        self
    }

    /// Sets the default display equation base font size in typographic points.
    pub fn with_default_block_font_size_pt(mut self, font_size_pt: f32) -> Self {
        self.default_block_font_size_pt = font_size_pt.clamp(8.0, 48.0);
        self
    }

    /// Sets the per-tier LRU cache capacity.
    pub fn with_cache_capacity(mut self, cache_capacity: usize) -> Self {
        self.cache_capacity = cache_capacity.max(8);
        self
    }

    /// Enables or disables automatic `/equation` and `/math` slash completion registration.
    pub const fn with_slash_completion(mut self, enabled: bool) -> Self {
        self.register_slash_completion = enabled;
        self
    }
}

/// Built-in LaTeX equation [`ExtensionPlugin`] registering both [`EquationBlockSpec`] and
/// [`InlineEquationSpec`] renderers, editing commands, anchored inline popover editing, status
/// queries, and slash completions onto a [`RichDocumentView`].
pub struct EquationExtension {
    backend: Arc<dyn EquationBackend>,
    config: EquationConfig,
}

impl EquationExtension {
    /// Creates a built-in [`EquationExtension`] using [`crate::model::extensions::equation::BuiltInEquationBackend`].
    #[cfg(feature = "equation")]
    pub fn builtin() -> Self {
        Self::with_backend(crate::model::extensions::equation::BuiltInEquationBackend::new())
    }

    /// Creates an [`EquationExtension`] backed by a custom [`EquationBackend`].
    pub fn with_backend(backend: impl EquationBackend) -> Self {
        Self {
            backend: Arc::new(backend),
            config: EquationConfig::default(),
        }
    }

    /// Creates an [`EquationExtension`] from a shared [`EquationBackend`] trait object.
    pub fn with_shared_backend(backend: Arc<dyn EquationBackend>) -> Self {
        Self {
            backend,
            config: EquationConfig::default(),
        }
    }

    /// Applies custom [`EquationConfig`] options.
    pub fn with_config(mut self, config: EquationConfig) -> Self {
        self.config = config;
        self
    }
}

impl ExtensionPlugin for EquationExtension {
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
        let state = Rc::new(RefCell::new(EquationRuntimeState::new(
            self.backend,
            svg_renderer,
            self.config,
            cx.entity().downgrade(),
        )));

        view.register_block_renderer(
            EquationBlockRenderer {
                state: Rc::clone(&state),
            },
            cx,
        )?;

        view.register_inline_renderer(
            InlineEquationRenderer {
                state: Rc::clone(&state),
            },
            cx,
        )?;

        view.register_edit_command::<InsertEquationBlock>(|command, context| {
            let mut data = EquationBlockData::new(command.source.clone());
            data.numbering = command.numbering.clone();
            data.label = command.label.clone();
            let block_id = context.reserve_block_id();
            let block = BlockNode::new(
                block_id,
                BlockKind::leaf::<EquationBlockSpec>(data),
                BlockStyle {
                    space_before_pt: Some(8.0),
                    space_after_pt: Some(10.0),
                    ..BlockStyle::default()
                },
            );
            let insert_index = context
                .selection()
                .and_then(|selection| match selection {
                    DocumentSelection::Text { focus, .. } => focus.top_level_block_id(),
                    DocumentSelection::TableCells { table_id, .. } => Some(*table_id),
                })
                .and_then(|active_id| {
                    context
                        .document()
                        .blocks
                        .iter()
                        .position(|candidate| candidate.id == active_id)
                })
                .map(|position| position + 1)
                .unwrap_or_else(|| context.document().blocks.len());
            Some(Transaction::new(vec![Step::InsertBlock {
                index: insert_index,
                block,
            }]))
        })?;

        view.register_edit_command::<UpdateEquationBlock>(|command, context| {
            let block = context.document().find_block(command.block_id)?;
            let mut data = block
                .kind
                .read_data::<EquationBlockSpec>()
                .ok()?
                .into_owned();
            if data.source == command.source {
                return None;
            }
            data.source = command.source.clone();
            context.set_history_group(HistoryMergeGroup::Typing {
                block_id: command.block_id,
            });
            Some(Transaction::new(vec![Step::update_block_data::<
                EquationBlockSpec,
            >(command.block_id, data)]))
        })?;

        view.register_edit_command::<SetEquationNumbering>(|command, context| {
            let block = context.document().find_block(command.block_id)?;
            let mut data = block
                .kind
                .read_data::<EquationBlockSpec>()
                .ok()?
                .into_owned();
            if data.numbering == command.numbering {
                return None;
            }
            data.numbering = command.numbering.clone();
            Some(Transaction::new(vec![Step::update_block_data::<
                EquationBlockSpec,
            >(command.block_id, data)]))
        })?;

        view.register_edit_command::<InsertInlineEquation>(|command, context| {
            let DocumentSelection::Text { anchor, focus, .. } = context.selection()? else {
                return None;
            };
            let block_id = focus.leaf_block_id()?;
            let block = context.document().find_block(block_id)?;
            let inline = block.kind.inline_content()?;
            let mut steps = Vec::new();
            let insert_offset = if anchor.leaf_block_id() == Some(block_id) {
                let start = anchor.offset.min(focus.offset).min(inline.len());
                let end = anchor.offset.max(focus.offset).min(inline.len());
                if end > start {
                    steps.push(Step::DeleteRange {
                        block_id,
                        range: start..end,
                    });
                }
                start
            } else {
                focus.offset.min(inline.len())
            };
            let inherited_style: InlineStyle = inline.style_at_caret(insert_offset);
            let mut content = InlineContent::empty();
            content.push_object(
                InlineObject::custom::<InlineEquationSpec>(InlineEquationData::new(
                    command.source.clone(),
                )),
                inherited_style,
            );
            steps.push(Step::InsertContent {
                block_id,
                offset: insert_offset,
                content,
            });
            Some(Transaction::new(steps))
        })?;

        view.register_edit_command::<UpdateInlineEquation>(|command, context| {
            let block = context.document().find_block(command.block_id)?;
            let inline = block.kind.inline_content()?;
            let entry = inline.object_by_id(command.object_id)?;
            let mut data = entry
                .object
                .read_data::<InlineEquationSpec>()
                .ok()?
                .into_owned();
            if data.source == command.source {
                return None;
            }
            data.source = command.source.clone();
            context.set_history_group(HistoryMergeGroup::Typing {
                block_id: command.block_id,
            });
            Some(Transaction::new(vec![Step::update_inline_data::<
                InlineEquationSpec,
            >(
                command.block_id,
                command.object_id,
                data,
            )]))
        })?;

        let set_mode_state = Rc::clone(&state);
        view.register_read_command::<SetEquationViewMode>(move |command, context| {
            let Some(block) = context.document().find_block(command.block_id) else {
                return ReadCommandOutcome::NoOp;
            };
            if block.kind.read_data::<EquationBlockSpec>().is_err() {
                return ReadCommandOutcome::NoOp;
            }
            let mut runtime = set_mode_state.borrow_mut();
            if runtime.view_mode(command.block_id) == command.mode {
                return ReadCommandOutcome::NoOp;
            }
            runtime.set_view_mode(command.block_id, command.mode);
            context.invalidate_block_layout(command.block_id);
            ReadCommandOutcome::Executed
        })?;

        let toggle_mode_state = Rc::clone(&state);
        view.register_read_command::<ToggleEquationViewMode>(move |command, context| {
            let Some(block) = context.document().find_block(command.block_id) else {
                return ReadCommandOutcome::NoOp;
            };
            if block.kind.read_data::<EquationBlockSpec>().is_err() {
                return ReadCommandOutcome::NoOp;
            }
            let mut runtime = toggle_mode_state.borrow_mut();
            let next = match runtime.view_mode(command.block_id) {
                EquationViewMode::Rendered => EquationViewMode::Edit,
                EquationViewMode::Edit => EquationViewMode::Rendered,
            };
            runtime.set_view_mode(command.block_id, next);
            context.invalidate_block_layout(command.block_id);
            ReadCommandOutcome::Executed
        })?;

        let open_inline_state = Rc::clone(&state);
        view.register_read_command::<OpenInlineEquationEditor>(move |command, context| {
            let Some(block) = context.document().find_block(command.block_id) else {
                return ReadCommandOutcome::NoOp;
            };
            let Some(inline) = block.kind.inline_content() else {
                return ReadCommandOutcome::NoOp;
            };
            let Some(entry) = inline.object_by_id(command.object_id) else {
                return ReadCommandOutcome::NoOp;
            };
            if entry.object.read_data::<InlineEquationSpec>().is_err() {
                return ReadCommandOutcome::NoOp;
            }
            open_inline_state.borrow_mut().pending_inline_editor =
                Some((command.block_id, command.object_id));
            ReadCommandOutcome::Executed
        })?;

        let close_inline_state = Rc::clone(&state);
        view.register_read_command::<CloseInlineEquationEditor>(move |_command, _context| {
            let mut runtime = close_inline_state.borrow_mut();
            let had_open =
                runtime.active_inline_editor.is_some() || runtime.pending_inline_editor.is_some();
            runtime.active_inline_editor = None;
            runtime.pending_inline_editor = None;
            if had_open {
                ReadCommandOutcome::Executed
            } else {
                ReadCommandOutcome::NoOp
            }
        })?;

        let overlay_state = Rc::clone(&state);
        cx.subscribe_self(move |this, event: &RichDocumentEvent, cx| {
            if let RichDocumentEvent::CommandExecuted {
                command_id,
                outcome,
                ..
            } = event
            {
                if *command_id == OpenInlineEquationEditor::ID
                    && *outcome == CommandOutcome::Executed
                    && this.policy().editing.enabled
                {
                    let target = overlay_state.borrow_mut().pending_inline_editor.take();
                    if let Some((block_id, object_id)) = target {
                        let spec = build_inline_equation_overlay_spec(
                            block_id,
                            object_id,
                            Rc::clone(&overlay_state),
                        );
                        this.set_overlay(spec, cx);
                    }
                } else if *command_id == CloseInlineEquationEditor::ID {
                    overlay_state.borrow_mut().active_inline_editor = None;
                    this.remove_overlay(&OverlayId::from(INLINE_EQUATION_EDITOR_OVERLAY_ID), cx);
                }
            }
        })
        .detach();

        let query_state = Rc::clone(&state);
        view.register_query::<EquationBlockStatusQuery>(move |query, context| {
            let block = context.document().find_block(query.block_id)?;
            let data = block.kind.read_data::<EquationBlockSpec>().ok()?;
            let runtime = query_state.borrow();
            Some(runtime.block_status(query.block_id, &data))
        })?;

        view.register_input_rule(EquationInputRule::Display);
        view.register_input_rule(EquationInputRule::Inline);

        if register_slash {
            view.register_slash_command(equation_slash_command())?;
        }

        Ok(())
    }
}

impl RichDocumentView {
    /// Installs the built-in RaTeX equation extension with default configuration.
    #[cfg(feature = "equation")]
    pub fn install_equation(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.install_extension(EquationExtension::builtin(), cx)
    }

    /// Installs a configured [`EquationExtension`] onto this view.
    pub fn install_equation_with(
        &mut self,
        extension: EquationExtension,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.install_extension(extension, cx)
    }
}

enum EquationInputRule {
    Display,
    Inline,
}

mod runtime;
use runtime::{
    ActiveInlineEditor, BackgroundRenderOutcome, CompileKey, CompiledEquation,
    EquationRuntimeState, EquationVisual, InFlightTarget, LastValidEquation, MetricsKey, RasterKey,
    equation_slash_command, quantize_device_px,
};

mod block_measurement;
use block_measurement::{
    EquationBlockRenderer, fit_display_equation, measure_block_editor_height,
    measure_block_preview_height,
};

mod renderers;
use renderers::{InlineEquationRenderer, estimate_inline_width_px};

mod inline_preview;
use inline_preview::{
    build_equation_preview_element, build_inline_equation_overlay_spec,
    run_background_compile_and_raster,
};

mod block_header;
use block_header::{build_block_edit_header, build_rendered_hover_menu, escape_html};
