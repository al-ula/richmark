use super::*;
use std::collections::VecDeque;

const MAX_DIMENSION_CACHE_ENTRIES: usize = 512;

#[derive(Clone, Copy, Debug)]
pub(super) enum PremeasuredDiagram {
    Ready {
        intrinsic_width: f32,
        intrinsic_height: f32,
    },
    Error,
}

struct CompileCacheEntry {
    last_used: u64,
    diagram: CompiledDiagram,
}

struct RasterCacheEntry {
    last_used: u64,
    image: Arc<RenderImage>,
}

#[derive(Clone)]
pub(super) struct LastValidDiagram {
    pub(super) image: Arc<RenderImage>,
    pub(super) intrinsic_width: f32,
    pub(super) intrinsic_height: f32,
    pub(super) view_box: SvgViewBox,
    pub(super) labels: Vec<MermaidSvgLabel>,
}

pub(super) struct ActiveLabelEdit {
    pub(super) block_id: BlockId,
    pub(super) label_text: String,
    pub(super) occurrence: usize,
    pub(super) editor: Entity<MermaidLabelEditor>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SplitDragState {
    pub(super) block_id: BlockId,
    pub(super) start_x: f32,
    pub(super) start_ratio: f32,
    pub(super) container_width: f32,
}

pub(super) enum BackgroundRenderOutcome {
    Ready {
        compile_key: CompileKey,
        raster_key: RasterKey,
        intrinsic_width: f32,
        intrinsic_height: f32,
        view_box: SvgViewBox,
        labels: Vec<MermaidSvgLabel>,
        parsed_svg: Arc<ParsedSvg>,
        image: Arc<RenderImage>,
    },
    Error {
        compile_key: CompileKey,
        error: MermaidRenderError,
    },
}

pub(super) struct MermaidRuntimeState {
    pub(super) backend: Arc<dyn MermaidBackend>,
    pub(super) svg_renderer: SvgRenderer,
    pub(super) config: MermaidConfig,
    pub(super) parent_view: WeakEntity<RichDocumentView>,
    pub(super) clock: u64,
    compile_cache: HashMap<CompileKey, CompileCacheEntry>,
    raster_cache: HashMap<RasterKey, RasterCacheEntry>,
    pub(super) dimension_cache: HashMap<u64, PremeasuredDiagram>,
    pub(super) premeasure_queue: VecDeque<(u64, String)>,
    pub(super) premeasure_blocks: HashMap<u64, Vec<BlockId>>,
    pub(super) premeasure_task: Option<Task<()>>,
    pub(super) in_flight: HashMap<BlockId, (RasterKey, Task<()>)>,
    pub(super) last_valid_diagram: HashMap<BlockId, LastValidDiagram>,
    pub(super) block_modes: HashMap<BlockId, MermaidViewMode>,
    pub(super) block_split_ratios: HashMap<BlockId, f32>,
    pub(super) split_drag: Option<SplitDragState>,
    pub(super) block_theme_hash: HashMap<BlockId, u64>,
    pub(super) block_measured_height: HashMap<BlockId, f32>,
    pub(super) draft_editors: HashMap<BlockId, Entity<MermaidSourceEditor>>,
    pub(super) active_label_edit: Option<ActiveLabelEdit>,
    pub(super) hovered_block: Option<BlockId>,
    pub(super) copied_block: Option<BlockId>,
    pub(super) copy_reset_task: Option<Task<()>>,
}

impl MermaidRuntimeState {
    pub(super) fn new(
        backend: Arc<dyn MermaidBackend>,
        svg_renderer: SvgRenderer,
        config: MermaidConfig,
        parent_view: WeakEntity<RichDocumentView>,
    ) -> Self {
        Self {
            backend,
            svg_renderer,
            config,
            parent_view,
            clock: 1,
            compile_cache: HashMap::new(),
            raster_cache: HashMap::new(),
            dimension_cache: HashMap::new(),
            premeasure_queue: VecDeque::new(),
            premeasure_blocks: HashMap::new(),
            premeasure_task: None,
            in_flight: HashMap::new(),
            last_valid_diagram: HashMap::new(),
            block_modes: HashMap::new(),
            block_split_ratios: HashMap::new(),
            split_drag: None,
            block_theme_hash: HashMap::new(),
            block_measured_height: HashMap::new(),
            draft_editors: HashMap::new(),
            active_label_edit: None,
            hovered_block: None,
            copied_block: None,
            copy_reset_task: None,
        }
    }

    pub(super) fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }

    pub(super) fn view_mode(&self, block_id: BlockId) -> MermaidViewMode {
        self.block_modes
            .get(&block_id)
            .copied()
            .unwrap_or(MermaidViewMode::Diagram)
    }

    pub(super) fn set_view_mode(&mut self, block_id: BlockId, mode: MermaidViewMode) {
        if mode == MermaidViewMode::Diagram {
            self.block_modes.remove(&block_id);
            self.draft_editors.remove(&block_id);
        } else {
            self.block_modes.insert(block_id, mode);
        }
        if mode == MermaidViewMode::Source
            && self
                .active_label_edit
                .as_ref()
                .is_some_and(|edit| edit.block_id == block_id)
        {
            self.active_label_edit = None;
        }
        if mode != MermaidViewMode::Split
            && self
                .split_drag
                .is_some_and(|drag| drag.block_id == block_id)
        {
            self.split_drag = None;
        }
    }

    pub(super) fn split_ratio(&self, block_id: BlockId) -> f32 {
        self.block_split_ratios
            .get(&block_id)
            .copied()
            .unwrap_or(DEFAULT_SPLIT_RATIO)
            .clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    }

    pub(super) fn set_split_ratio(&mut self, block_id: BlockId, ratio: f32) {
        let clamped = ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
        self.block_split_ratios.insert(block_id, clamped);
    }

    pub(super) fn insert_dimension(&mut self, source_hash: u64, diagram: PremeasuredDiagram) {
        if self.dimension_cache.len() >= MAX_DIMENSION_CACHE_ENTRIES
            && !self.dimension_cache.contains_key(&source_hash)
            && let Some(&evict_key) = self.dimension_cache.keys().next()
        {
            self.dimension_cache.remove(&evict_key);
        }
        self.dimension_cache.insert(source_hash, diagram);
    }

    pub(super) fn has_compiled_source(&self, source_hash: u64) -> bool {
        self.compile_cache
            .keys()
            .any(|key| key.source_hash == source_hash)
    }

    pub(super) fn lookup_compiled(&mut self, key: CompileKey) -> Option<&CompiledDiagram> {
        let tick = self.next_tick();
        let entry = self.compile_cache.get_mut(&key)?;
        entry.last_used = tick;
        Some(&entry.diagram)
    }

    pub(super) fn peek_compiled(&self, key: CompileKey) -> Option<&CompiledDiagram> {
        self.compile_cache.get(&key).map(|entry| &entry.diagram)
    }

    pub(super) fn insert_compiled(&mut self, key: CompileKey, diagram: CompiledDiagram) {
        let tick = self.next_tick();
        self.compile_cache.insert(
            key,
            CompileCacheEntry {
                last_used: tick,
                diagram,
            },
        );
        self.evict_compile_lru();
    }

    pub(super) fn lookup_raster(&mut self, key: RasterKey) -> Option<Arc<RenderImage>> {
        let tick = self.next_tick();
        let entry = self.raster_cache.get_mut(&key)?;
        entry.last_used = tick;
        Some(Arc::clone(&entry.image))
    }

    pub(super) fn stale_raster_for(
        &self,
        source_hash: u64,
        theme_hash: u64,
    ) -> Option<Arc<RenderImage>> {
        self.raster_cache
            .iter()
            .filter(|(key, _)| key.source_hash == source_hash && key.theme_hash == theme_hash)
            .max_by_key(|(_, entry)| entry.last_used)
            .map(|(_, entry)| Arc::clone(&entry.image))
    }

    pub(super) fn insert_raster(&mut self, key: RasterKey, image: Arc<RenderImage>) {
        let tick = self.next_tick();
        self.raster_cache.insert(
            key,
            RasterCacheEntry {
                last_used: tick,
                image,
            },
        );
        self.evict_raster_lru();
    }

    pub(super) fn evict_compile_lru(&mut self) {
        while self.compile_cache.len() > self.config.cache_capacity {
            let oldest = self
                .compile_cache
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| *key);
            if let Some(key) = oldest {
                self.compile_cache.remove(&key);
            } else {
                break;
            }
        }
    }

    pub(super) fn evict_raster_lru(&mut self) {
        while self.raster_cache.len() > self.config.cache_capacity {
            let oldest = self
                .raster_cache
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| *key);
            if let Some(key) = oldest {
                self.raster_cache.remove(&key);
            } else {
                break;
            }
        }
    }

    pub(super) fn block_status(&self, block_id: BlockId, source: &str) -> MermaidBlockStatus {
        let mode = self.view_mode(block_id);
        let source_hash = hash_mermaid_source(source);
        let theme_hash = self
            .block_theme_hash
            .get(&block_id)
            .copied()
            .unwrap_or_else(|| MermaidThemePalette::light().fingerprint());
        let compile_key = CompileKey {
            source_hash,
            theme_hash,
        };
        let render = if let Some(compiled) = self.peek_compiled(compile_key) {
            match compiled {
                CompiledDiagram::Ready {
                    intrinsic_width,
                    intrinsic_height,
                    ..
                } => MermaidRenderStatus::Ready {
                    intrinsic_width: *intrinsic_width,
                    intrinsic_height: *intrinsic_height,
                },
                CompiledDiagram::Error(error) => MermaidRenderStatus::Error(error.clone()),
            }
        } else if self.in_flight.contains_key(&block_id) {
            MermaidRenderStatus::Rendering
        } else {
            MermaidRenderStatus::Idle
        };
        MermaidBlockStatus { mode, render }
    }
}

pub(super) struct MermaidBlockRenderer<S> {
    pub(super) state: Rc<RefCell<MermaidRuntimeState>>,
    pub(super) spec: PhantomData<S>,
}

pub(super) fn measure_source_body_height(source: &str, pane_width: f32, zoom: f32) -> f32 {
    let pad_x = pt_to_px(CARD_PAD_X_PT, zoom);
    let inner_w = (pane_width - 2.0 * pad_x).max(40.0);
    let chars_per_line = (inner_w / pt_to_px(6.1, zoom)).floor().max(16.0) as usize;
    let visual_lines = source
        .split('\n')
        .map(|line| line.chars().count().max(1).div_ceil(chars_per_line))
        .sum::<usize>()
        .clamp(3, 18) as f32;
    pt_to_px(EDITOR_VERT_PADDING_PT, zoom) + visual_lines * pt_to_px(EDITOR_LINE_HEIGHT_PT, zoom)
}

pub(super) fn measure_diagram_body_height(
    runtime: &MermaidRuntimeState,
    block_id: BlockId,
    data: &MermaidData,
    pane_width: f32,
    zoom: f32,
    preserve_last_valid_on_error: bool,
) -> f32 {
    let pad_x = pt_to_px(CARD_PAD_X_PT, zoom);
    let pad_top = pt_to_px(CARD_PAD_TOP_PT, zoom);
    let pad_bottom = pt_to_px(CARD_PAD_BOTTOM_PT, zoom);
    let caption_h = if data
        .caption
        .as_deref()
        .is_some_and(|caption| !caption.trim().is_empty())
    {
        pt_to_px(CAPTION_HEIGHT_PT, zoom)
    } else {
        0.0
    };

    let source_hash = hash_mermaid_source(&data.source);
    let theme_hash = runtime
        .block_theme_hash
        .get(&block_id)
        .copied()
        .unwrap_or_else(|| MermaidThemePalette::light().fingerprint());
    let max_body_w = (pane_width - 2.0 * pad_x - 2.0).max(16.0);
    let max_body_h = pt_to_px(
        data.max_height_pt
            .unwrap_or(runtime.config.default_max_height_pt)
            .max(64.0),
        zoom,
    );

    let body_h = match runtime.peek_compiled(CompileKey {
        source_hash,
        theme_hash,
    }) {
        Some(CompiledDiagram::Ready {
            intrinsic_width,
            intrinsic_height,
            ..
        }) => {
            let (_, fitted_h) = fit_diagram_size(
                *intrinsic_width,
                *intrinsic_height,
                max_body_w,
                max_body_h,
                zoom,
            );
            fitted_h
        }
        Some(CompiledDiagram::Error(_)) => {
            if preserve_last_valid_on_error
                && let Some(last_valid) = runtime.last_valid_diagram.get(&block_id)
            {
                let (_, fitted_h) = fit_diagram_size(
                    last_valid.intrinsic_width,
                    last_valid.intrinsic_height,
                    max_body_w,
                    max_body_h,
                    zoom,
                );
                fitted_h + pt_to_px(22.0, zoom)
            } else {
                pt_to_px(ERROR_BODY_HEIGHT_PT, zoom)
            }
        }
        None => match runtime.dimension_cache.get(&source_hash) {
            Some(PremeasuredDiagram::Ready {
                intrinsic_width,
                intrinsic_height,
            }) => {
                let (_, fitted_h) = fit_diagram_size(
                    *intrinsic_width,
                    *intrinsic_height,
                    max_body_w,
                    max_body_h,
                    zoom,
                );
                fitted_h
            }
            Some(PremeasuredDiagram::Error) => {
                if preserve_last_valid_on_error
                    && let Some(last_valid) = runtime.last_valid_diagram.get(&block_id)
                {
                    let (_, fitted_h) = fit_diagram_size(
                        last_valid.intrinsic_width,
                        last_valid.intrinsic_height,
                        max_body_w,
                        max_body_h,
                        zoom,
                    );
                    fitted_h + pt_to_px(22.0, zoom)
                } else {
                    pt_to_px(ERROR_BODY_HEIGHT_PT, zoom)
                }
            }
            None => {
                if let Some(last_valid) = runtime.last_valid_diagram.get(&block_id) {
                    let (_, fitted_h) = fit_diagram_size(
                        last_valid.intrinsic_width,
                        last_valid.intrinsic_height,
                        max_body_w,
                        max_body_h,
                        zoom,
                    );
                    fitted_h
                } else {
                    pt_to_px(PLACEHOLDER_BODY_HEIGHT_PT, zoom)
                }
            }
        },
    };

    pad_top + body_h + pad_bottom + caption_h
}

pub(super) fn measure_block_size(
    runtime: &MermaidRuntimeState,
    block_id: BlockId,
    data: &MermaidData,
    max_width: f32,
    zoom: f32,
) -> (f32, f32) {
    let width = max_width.max(120.0);
    let header_h = pt_to_px(CARD_HEADER_HEIGHT_PT, zoom);
    let body_height = match runtime.view_mode(block_id) {
        MermaidViewMode::Source => measure_source_body_height(&data.source, width, zoom),
        MermaidViewMode::Diagram => {
            measure_diagram_body_height(runtime, block_id, data, width, zoom, false)
        }
        MermaidViewMode::Split => {
            let side_by_side = width >= pt_to_px(SPLIT_MIN_SIDE_BY_SIDE_WIDTH_PT, zoom);
            if side_by_side {
                let divider_w = pt_to_px(SPLIT_DIVIDER_HIT_PT, zoom);
                let ratio = runtime.split_ratio(block_id);
                let left_w = ((width - divider_w) * ratio).max(100.0);
                let right_w = (width - divider_w - left_w).max(100.0);
                let source_h = measure_source_body_height(&data.source, left_w, zoom);
                let diagram_h =
                    measure_diagram_body_height(runtime, block_id, data, right_w, zoom, true);
                source_h
                    .max(diagram_h)
                    .max(pt_to_px(SPLIT_MIN_BODY_HEIGHT_PT, zoom))
            } else {
                let source_h = measure_source_body_height(&data.source, width, zoom);
                let diagram_h =
                    measure_diagram_body_height(runtime, block_id, data, width, zoom, true);
                source_h + diagram_h + 1.0
            }
        }
    };
    let height = (header_h + body_height).max(pt_to_px(CARD_HEADER_HEIGHT_PT + 32.0, zoom));
    (width, height)
}

pub(super) fn schedule_diagram_premeasurement(
    state: &Rc<RefCell<MermaidRuntimeState>>,
    blocks: &[(BlockId, &MermaidData)],
    cx: &mut App,
) {
    let should_spawn = {
        let mut runtime = state.borrow_mut();
        for &(block_id, data) in blocks {
            if runtime.view_mode(block_id) != MermaidViewMode::Diagram
                || runtime.draft_editors.contains_key(&block_id)
                || runtime.in_flight.contains_key(&block_id)
            {
                continue;
            }
            let source_hash = hash_mermaid_source(&data.source);
            if runtime.dimension_cache.contains_key(&source_hash)
                || runtime.has_compiled_source(source_hash)
            {
                continue;
            }
            let block_list = runtime.premeasure_blocks.entry(source_hash).or_default();
            let first_for_hash = block_list.is_empty();
            if !block_list.contains(&block_id) {
                block_list.push(block_id);
            }
            if first_for_hash {
                runtime
                    .premeasure_queue
                    .push_back((source_hash, data.source.clone()));
            }
        }
        runtime.premeasure_task.is_none() && !runtime.premeasure_queue.is_empty()
    };

    if !should_spawn {
        return;
    }

    let state_weak = Rc::downgrade(state);
    let task = cx.spawn(async move |async_app: &mut AsyncApp| {
        loop {
            let next = async_app.update(|_cx| {
                let state_rc = state_weak.upgrade()?;
                let mut runtime = state_rc.borrow_mut();
                while let Some((source_hash, source)) = runtime.premeasure_queue.pop_front() {
                    if runtime.dimension_cache.contains_key(&source_hash)
                        || runtime.has_compiled_source(source_hash)
                    {
                        runtime.premeasure_blocks.remove(&source_hash);
                        continue;
                    }
                    let backend = Arc::clone(&runtime.backend);
                    return Some((source_hash, source, backend));
                }
                runtime.premeasure_task = None;
                None
            });
            let Some((source_hash, source, backend)) = next else {
                break;
            };

            let premeasured = async_app
                .background_executor()
                .spawn(async move {
                    let palette = MermaidThemePalette::light();
                    match backend.render_svg(&source, &palette) {
                        Ok(svg)
                            if svg.intrinsic_width.is_finite()
                                && svg.intrinsic_height.is_finite()
                                && svg.intrinsic_width > 0.0
                                && svg.intrinsic_height > 0.0 =>
                        {
                            PremeasuredDiagram::Ready {
                                intrinsic_width: svg.intrinsic_width,
                                intrinsic_height: svg.intrinsic_height,
                            }
                        }
                        _ => PremeasuredDiagram::Error,
                    }
                })
                .await;

            let keep_going = async_app.update(|cx| {
                let Some(state_rc) = state_weak.upgrade() else {
                    return false;
                };
                let (parent_view, affected_blocks) = {
                    let mut runtime = state_rc.borrow_mut();
                    runtime.insert_dimension(source_hash, premeasured);
                    let blocks = runtime
                        .premeasure_blocks
                        .remove(&source_hash)
                        .unwrap_or_default();
                    (runtime.parent_view.clone(), blocks)
                };
                if !affected_blocks.is_empty()
                    && let Some(view) = parent_view.upgrade()
                {
                    view.update(cx, |view, cx| {
                        view.refresh_estimated_block_heights(&affected_blocks, cx);
                    });
                }
                true
            });
            if !keep_going {
                break;
            }
        }
    });
    state.borrow_mut().premeasure_task = Some(task);
}
