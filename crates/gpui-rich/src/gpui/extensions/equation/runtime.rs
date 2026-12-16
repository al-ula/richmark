use super::*;
use crate::model::lru::LruCache;

const MIN_LAST_VALID_BLOCK_ENTRIES: usize = 64;
const MIN_LAST_VALID_INLINE_ENTRIES: usize = 128;

impl InputRule for EquationInputRule {
    fn feature(&self) -> InputRuleFeature {
        match self {
            Self::Display => InputRuleFeature::Blocks,
            Self::Inline => InputRuleFeature::InlineObjects,
        }
    }

    fn plan(&self, context: &InputRuleContext<'_>) -> Option<InputRuleMatch> {
        let block_id = context.block.id;
        let prefix = context.prefix();
        match self {
            Self::Display => {
                if context.typed != " "
                    || prefix != "$$"
                    || context.caret.offset != context.inline.len()
                    || !context.block.kind.is_paragraph()
                    || context.document.is_editable_slot(block_id)
                {
                    return None;
                }
                Some(InputRuleMatch {
                    transaction: Transaction::new(vec![
                        Step::SetBlockKind {
                            block_id,
                            kind: BlockKind::leaf::<EquationBlockSpec>(EquationBlockData::new("")),
                        },
                        Step::SetBlockStyle {
                            block_id,
                            style: BlockStyle {
                                space_before_pt: Some(8.0),
                                space_after_pt: Some(10.0),
                                ..BlockStyle::default()
                            },
                        },
                    ])
                    .with_selections(None, Some(context.caret_at(0))),
                    after_apply: Some(RichCommand::extension(SetEquationViewMode {
                        block_id,
                        mode: EquationViewMode::Edit,
                    })),
                })
            }
            Self::Inline => {
                if context.typed != "$" || context.block.kind.code_block_data().is_some() {
                    return None;
                }
                let line = prefix.rsplit('\n').next()?;
                let start = line.rfind('$')?;
                let before = line.get(..start)?;
                let source = line.get(start + 1..)?;
                if before.ends_with('$')
                    || is_escaped(before)
                    || source.is_empty()
                    || source.starts_with(char::is_whitespace)
                    || source.ends_with(char::is_whitespace)
                    || source.contains(OBJECT_REPLACEMENT_CHAR)
                    || is_escaped(source)
                {
                    return None;
                }
                let offset = prefix.len() - line.len() + start;
                let mut content = InlineContent::empty();
                content.push_object(
                    InlineObject::custom::<InlineEquationSpec>(InlineEquationData::new(source)),
                    context.inline.style_at_caret(offset),
                );
                let end = offset + content.len();
                Some(
                    Transaction::new(vec![
                        Step::DeleteRange {
                            block_id,
                            range: offset..context.caret.offset,
                        },
                        Step::InsertContent {
                            block_id,
                            offset,
                            content,
                        },
                    ])
                    .with_selections(None, Some(context.caret_at(end)))
                    .into(),
                )
            }
        }
    }
}

pub(super) fn equation_slash_command() -> SlashCommandSpec {
    const DEFAULT_DISPLAY: &str = r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}";
    const DEFAULT_INLINE: &str = r"E = mc^2";

    SlashCommandSpec::with_handler(
        "math",
        "Equation",
        "Insert a LaTeX display or inline equation",
        Rc::new(|invocation| {
            let source = invocation.raw_tail.trim();
            let formula = if source.is_empty() {
                DEFAULT_DISPLAY
            } else {
                source
            };
            Some(CompletionAccept::command(RichCommand::extension(
                InsertEquationBlock::new(formula),
            )))
        }),
    )
    .with_aliases(["equation", "latex", "tex"])
    .with_keywords([
        "math", "equation", "latex", "tex", "formula", "display", "inline",
    ])
    .with_badge("math")
    .with_category("Math")
    .with_placement(SlashPlacement::BlockInsert)
    .with_args(vec![
        SlashArgSpec::optional_rest("latex").with_description("Optional LaTeX expression"),
    ])
    .with_detail(
        CompletionDetail::new(
            "LaTeX Equation",
            "Inserts a LaTeX equation. Use /math <latex> for a display block or /math inline <latex> for inline math.",
        )
        .with_preview(DEFAULT_DISPLAY),
    )
    .with_subcommands(vec![
        SlashSubcommandSpec::with_handler(
            "block",
            "Equation Block",
            "Insert a centered LaTeX display equation",
            Rc::new(|invocation| {
                let source = invocation.raw_tail.trim();
                let formula = if source.is_empty() {
                    DEFAULT_DISPLAY
                } else {
                    source
                };
                Some(CompletionAccept::command(RichCommand::extension(
                    InsertEquationBlock::new(formula),
                )))
            }),
        )
        .with_aliases(["display", "eq"])
        .with_keywords(["display", "block", "math", "latex", "equation"])
        .with_badge("math")
        .with_placement(SlashPlacement::BlockInsert)
        .with_args(vec![
            SlashArgSpec::optional_rest("latex").with_description("Display LaTeX expression"),
        ])
        .promoted(true)
        .with_detail(
            CompletionDetail::new(
                "Display Equation",
                "Inserts a centered LaTeX display block rendered with RaTeX.",
            )
            .with_preview(DEFAULT_DISPLAY),
        ),
        SlashSubcommandSpec::with_handler(
            "inline",
            "Inline Equation",
            "Insert an inline LaTeX formula aligned to prose",
            Rc::new(|invocation| {
                let source = invocation.raw_tail.trim();
                let formula = if source.is_empty() {
                    DEFAULT_INLINE
                } else {
                    source
                };
                Some(CompletionAccept::command(RichCommand::extension(
                    InsertInlineEquation::new(formula),
                )))
            }),
        )
        .with_aliases(["inline-math", "formula"])
        .with_keywords(["inline", "inline math", "formula", "math", "latex"])
        .with_badge("inline")
        .with_placement(SlashPlacement::Inline)
        .with_args(vec![
            SlashArgSpec::optional_rest("latex").with_description("Inline LaTeX expression"),
        ])
        .promoted(true)
        .with_detail(
            CompletionDetail::new(
                "Inline Equation",
                "Inserts a baseline-aligned inline LaTeX formula. Click it to edit.",
            )
            .with_preview(DEFAULT_INLINE),
        ),
    ])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct MetricsKey {
    pub(super) source_hash: u64,
    pub(super) mode: EquationDisplayMode,
    pub(super) font_size_tenth: i32,
}

impl MetricsKey {
    pub(super) fn new(source_hash: u64, mode: EquationDisplayMode, font_size_pt: f32) -> Self {
        Self {
            source_hash,
            mode,
            font_size_tenth: (font_size_pt * 10.0).round() as i32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CompileKey {
    pub(super) source_hash: u64,
    pub(super) options_hash: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct RasterKey {
    pub(super) source_hash: u64,
    pub(super) options_hash: u64,
    pub(super) target_width_dev: u32,
    pub(super) target_height_dev: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum InFlightTarget {
    Block(BlockId),
    Inline(BlockId, InlineObjectId),
}

pub(super) enum CompiledEquation {
    Ready {
        width_pt: f32,
        height_pt: f32,
        depth_pt: f32,
        parsed_svg: Arc<ParsedSvg>,
    },
    Error(EquationRenderError),
}

#[derive(Clone)]
pub(super) struct LastValidEquation {
    pub(super) image: Arc<RenderImage>,
    pub(super) width_pt: f32,
    pub(super) height_pt: f32,
    pub(super) depth_pt: f32,
}

pub(super) struct ActiveInlineEditor {
    pub(super) block_id: BlockId,
    pub(super) object_id: InlineObjectId,
    pub(super) editor: Entity<InlineEquationPopoverEditor>,
}

pub(super) enum BackgroundRenderOutcome {
    Ready {
        metrics_key: MetricsKey,
        compile_key: CompileKey,
        raster_key: RasterKey,
        width_pt: f32,
        height_pt: f32,
        depth_pt: f32,
        parsed_svg: Arc<ParsedSvg>,
        image: Arc<RenderImage>,
    },
    Error {
        compile_key: CompileKey,
        error: EquationRenderError,
    },
}

pub(super) struct EquationRuntimeState {
    pub(super) backend: Arc<dyn EquationBackend>,
    pub(super) svg_renderer: SvgRenderer,
    pub(super) config: EquationConfig,
    pub(super) parent_view: WeakEntity<RichDocumentView>,
    pub(super) metrics_cache: LruCache<MetricsKey, (f32, f32, f32)>,
    compile_cache: LruCache<CompileKey, CompiledEquation>,
    raster_cache: LruCache<RasterKey, Arc<RenderImage>>,
    pub(super) in_flight: HashMap<InFlightTarget, (RasterKey, Task<()>)>,
    pub(super) last_valid_block: LruCache<BlockId, LastValidEquation>,
    pub(super) last_valid_inline: LruCache<(BlockId, InlineObjectId), LastValidEquation>,
    pub(super) block_modes: HashMap<BlockId, EquationViewMode>,
    pub(super) block_options_hash: HashMap<BlockId, u64>,
    pub(super) inline_last_error: HashMap<(BlockId, InlineObjectId), String>,
    pub(super) block_editors: HashMap<BlockId, Entity<EquationBlockSourceEditor>>,
    pub(super) pending_inline_editor: Option<(BlockId, InlineObjectId)>,
    pub(super) active_inline_editor: Option<ActiveInlineEditor>,
    pub(super) hovered_block: Option<BlockId>,
    pub(super) copied_block: Option<BlockId>,
    pub(super) copy_reset_task: Option<Task<()>>,
}

impl EquationRuntimeState {
    pub(super) fn new(
        backend: Arc<dyn EquationBackend>,
        svg_renderer: SvgRenderer,
        config: EquationConfig,
        parent_view: WeakEntity<RichDocumentView>,
    ) -> Self {
        let cache_capacity = config.cache_capacity.max(1);
        let metrics_capacity = cache_capacity.saturating_mul(4).max(64);
        let last_valid_block_capacity = cache_capacity.max(MIN_LAST_VALID_BLOCK_ENTRIES);
        let last_valid_inline_capacity = cache_capacity
            .saturating_mul(2)
            .max(MIN_LAST_VALID_INLINE_ENTRIES);
        Self {
            backend,
            svg_renderer,
            config,
            parent_view,
            metrics_cache: LruCache::new(metrics_capacity),
            compile_cache: LruCache::new(cache_capacity),
            raster_cache: LruCache::new(cache_capacity),
            in_flight: HashMap::new(),
            last_valid_block: LruCache::new(last_valid_block_capacity),
            last_valid_inline: LruCache::new(last_valid_inline_capacity),
            block_modes: HashMap::new(),
            block_options_hash: HashMap::new(),
            inline_last_error: HashMap::new(),
            block_editors: HashMap::new(),
            pending_inline_editor: None,
            active_inline_editor: None,
            hovered_block: None,
            copied_block: None,
            copy_reset_task: None,
        }
    }

    pub(super) fn view_mode(&self, block_id: BlockId) -> EquationViewMode {
        self.block_modes
            .get(&block_id)
            .copied()
            .unwrap_or(EquationViewMode::Rendered)
    }

    pub(super) fn set_view_mode(&mut self, block_id: BlockId, mode: EquationViewMode) {
        if mode == EquationViewMode::Rendered {
            self.block_modes.remove(&block_id);
            self.block_editors.remove(&block_id);
        } else {
            self.block_modes.insert(block_id, mode);
        }
    }

    pub(super) fn lookup_compiled(&mut self, key: CompileKey) -> Option<&CompiledEquation> {
        self.compile_cache.get(&key)
    }

    pub(super) fn peek_compiled(&self, key: CompileKey) -> Option<&CompiledEquation> {
        self.compile_cache.peek(&key)
    }

    pub(super) fn insert_compiled(&mut self, key: CompileKey, equation: CompiledEquation) {
        self.compile_cache.insert(key, equation);
    }

    pub(super) fn lookup_raster(&mut self, key: RasterKey) -> Option<Arc<RenderImage>> {
        self.raster_cache.get(&key).map(Arc::clone)
    }

    pub(super) fn stale_raster_for(
        &self,
        source_hash: u64,
        options_hash: u64,
    ) -> Option<Arc<RenderImage>> {
        self.raster_cache
            .iter()
            .find(|(key, _)| key.source_hash == source_hash && key.options_hash == options_hash)
            .map(|(_, image)| Arc::clone(image))
    }

    pub(super) fn insert_raster(&mut self, key: RasterKey, image: Arc<RenderImage>) {
        self.raster_cache.insert(key, image);
    }

    pub(super) fn insert_metrics(&mut self, key: MetricsKey, metrics: (f32, f32, f32)) {
        self.metrics_cache.insert(key, metrics);
    }

    pub(super) fn block_font_size_pt(&self, data: &EquationBlockData) -> f32 {
        data.font_size_pt
            .filter(|size| size.is_finite() && *size > 0.0)
            .unwrap_or(self.config.default_block_font_size_pt)
            .clamp(8.0, 48.0)
    }

    pub(super) fn block_status(
        &self,
        block_id: BlockId,
        data: &EquationBlockData,
    ) -> EquationBlockStatus {
        let mode = self.view_mode(block_id);
        let source_hash = hash_equation_source(&data.source);
        let default_options =
            EquationRenderOptions::display(self.block_font_size_pt(data), RgbaColor::BLACK);
        let options_hash = self
            .block_options_hash
            .get(&block_id)
            .copied()
            .unwrap_or_else(|| default_options.fingerprint());
        let compile_key = CompileKey {
            source_hash,
            options_hash,
        };
        let render = if let Some(compiled) = self.peek_compiled(compile_key) {
            match compiled {
                CompiledEquation::Ready {
                    width_pt,
                    height_pt,
                    depth_pt,
                    ..
                } => EquationRenderStatus::Ready {
                    width_pt: *width_pt,
                    height_pt: *height_pt,
                    depth_pt: *depth_pt,
                },
                CompiledEquation::Error(error) => EquationRenderStatus::Error(error.clone()),
            }
        } else if self
            .in_flight
            .contains_key(&InFlightTarget::Block(block_id))
        {
            EquationRenderStatus::Rendering
        } else {
            EquationRenderStatus::Idle
        };
        EquationBlockStatus { mode, render }
    }
}

pub(super) enum EquationVisual {
    Image {
        image: Arc<RenderImage>,
        display_width: f32,
        display_height: f32,
        inline_error: Option<EquationRenderError>,
    },
    Loading,
    Error(EquationRenderError),
}

pub(super) fn quantize_device_px(value: f32) -> u32 {
    let clamped = value.max(1.0);
    if clamped <= 64.0 {
        clamped.round() as u32
    } else {
        (((clamped / 4.0).round() as u32) * 4).max(1)
    }
}
