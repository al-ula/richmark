use super::*;

impl<'view> QueryContext<'view> {
    pub(crate) fn new(
        document: &'view Document,
        selection: Option<&'view DocumentSelection>,
        policy: InteractionPolicy,
        search_state: &'view SearchState,
        table_context: Option<ActiveTableContext>,
    ) -> Self {
        Self {
            document,
            selection,
            policy,
            search_state,
            table_context,
        }
    }

    /// Borrows the current [`Document`] immutably.
    pub fn document(&self) -> &'view Document {
        self.document
    }

    /// Borrows the current [`DocumentSelection`], if any.
    pub fn selection(&self) -> Option<&'view DocumentSelection> {
        self.selection
    }

    /// Returns the view's active [`InteractionPolicy`].
    pub const fn policy(&self) -> InteractionPolicy {
        self.policy
    }

    /// Borrows the view's active [`SearchState`].
    pub fn search_state(&self) -> &'view SearchState {
        self.search_state
    }

    /// Returns the active [`ActiveTableContext`], if the selection is inside a table.
    pub const fn active_table_context(&self) -> Option<ActiveTableContext> {
        self.table_context
    }
}

/// Read-only document context with [`BlockId`] reservation supplied to an edit command planner.
///
/// Reserving IDs alone does not mutate [`Document`], emit mutation events, or add undo entries.
pub struct EditCommandContext<'document> {
    pub(super) document: &'document Document,
    pub(super) selection: Option<&'document DocumentSelection>,
    pub(super) next_block_id: u64,
    pub(super) history_group: HistoryMergeGroup,
}

impl<'document> EditCommandContext<'document> {
    pub(crate) fn new(
        document: &'document Document,
        selection: Option<&'document DocumentSelection>,
    ) -> Self {
        Self {
            document,
            selection,
            next_block_id: document.peek_next_block_id(),
            history_group: HistoryMergeGroup::Atomic,
        }
    }

    /// Borrows the current [`Document`] immutably.
    pub fn document(&self) -> &'document Document {
        self.document
    }

    /// Borrows the current [`DocumentSelection`], if any.
    pub fn selection(&self) -> Option<&'document DocumentSelection> {
        self.selection
    }

    /// Reserves a fresh [`BlockId`] for a new node planned inside the returned [`Transaction`].
    pub fn reserve_block_id(&mut self) -> BlockId {
        let id = BlockId(self.next_block_id);
        self.next_block_id = self.next_block_id.saturating_add(1);
        id
    }

    /// Allocates a [`ListId`] greater than any list currently in the document.
    pub fn alloc_list_id(&self) -> ListId {
        self.document.alloc_list_id()
    }

    /// Configures the undo [`HistoryMergeGroup`] applied when the returned [`Transaction`] commits.
    pub fn set_history_group(&mut self, history_group: HistoryMergeGroup) {
        self.history_group = history_group;
    }

    pub(crate) fn next_block_id(&self) -> u64 {
        self.next_block_id
    }

    pub(crate) fn history_group(&self) -> HistoryMergeGroup {
        self.history_group
    }
}

/// Internal resolved payload cache keyed by the raw `Arc<serde_json::Value>` pointer with
/// `Weak` liveness verification so unchanged raw payloads are decoded at most once across
/// measure, render, and clipboard callbacks.
struct PayloadCacheEntry<T> {
    source: Weak<serde_json::Value>,
    result: Result<Rc<T>, String>,
}

struct TypedPayloadCache<T> {
    entries: RefCell<HashMap<usize, PayloadCacheEntry<T>>>,
}

impl<T> Default for TypedPayloadCache<T> {
    fn default() -> Self {
        Self {
            entries: RefCell::new(HashMap::new()),
        }
    }
}

impl<T: Clone + serde::de::DeserializeOwned + 'static> TypedPayloadCache<T> {
    pub(super) fn clear(&self) {
        self.entries.borrow_mut().clear();
    }

    pub(super) fn with_resolved<R>(
        &self,
        data: &CustomPayload,
        callback: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        if let Some(borrowed) = data.downcast_ref::<T>() {
            return Ok(callback(borrowed));
        }
        let Some(raw_arc) = data.raw_json() else {
            return match data.try_as_typed::<T>() {
                Ok(cow) => Ok(callback(cow.as_ref())),
                Err(error) => Err(error.to_string()),
            };
        };

        let key = Arc::as_ptr(raw_arc) as usize;
        let cached = {
            let entries = self.entries.borrow();
            entries.get(&key).and_then(|entry| {
                let upgraded = entry.source.upgrade()?;
                Arc::ptr_eq(&upgraded, raw_arc).then(|| entry.result.clone())
            })
        };

        let resolved = match cached {
            Some(result) => result,
            None => {
                let decoded = serde_json::from_value::<T>((**raw_arc).clone())
                    .map(Rc::new)
                    .map_err(|error| error.to_string());
                let mut entries = self.entries.borrow_mut();
                if entries.len() >= 256 {
                    entries.retain(|_, entry| entry.source.strong_count() > 0);
                }
                entries.insert(
                    key,
                    PayloadCacheEntry {
                        source: Arc::downgrade(raw_arc),
                        result: decoded.clone(),
                    },
                );
                decoded
            }
        };

        match resolved {
            Ok(typed) => Ok(callback(typed.as_ref())),
            Err(message) => Err(message),
        }
    }
}

pub(crate) enum BlockCallbackResult<T> {
    Ok(T),
    Invalid(ExtensionDiagnosticKind),
}

pub(crate) enum InlineCallbackResult<T> {
    Ok(T),
    Invalid(ExtensionDiagnosticKind),
}

pub(crate) struct ErasedBlockRenderContext<'a> {
    pub(crate) shape: BlockShapeKind,
    pub(crate) block_id: BlockId,
    pub(crate) kind: &'a str,
    pub(crate) data: &'a CustomPayload,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) chrome: Insets,
    pub(crate) zoom: f32,
    pub(crate) theme: &'a RichTheme,
}

pub(crate) struct ErasedInlineMeasureContext<'a> {
    pub(crate) block_id: Option<BlockId>,
    pub(crate) object_id: InlineObjectId,
    pub(crate) data: &'a CustomPayload,
    pub(crate) font_size_pt: f32,
    pub(crate) text_color: RgbaColor,
    pub(crate) zoom: f32,
}

pub(crate) struct ErasedInlineRenderContext<'a> {
    pub(crate) block_id: BlockId,
    pub(crate) object_id: InlineObjectId,
    pub(crate) kind: &'a str,
    pub(crate) data: &'a CustomPayload,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) font_size_pt: f32,
    pub(crate) text_color: RgbaColor,
    pub(crate) zoom: f32,
    pub(crate) theme: &'a RichTheme,
}

pub(crate) trait ErasedBlockRenderer {
    fn clear_cache(&self);
    fn measure_leaf(
        &self,
        block_id: BlockId,
        data: &CustomPayload,
        max_width: f32,
        zoom: f32,
        window: &Window,
    ) -> BlockCallbackResult<Size>;
    fn estimate_leaf_height(
        &self,
        block_id: BlockId,
        data: &CustomPayload,
        max_width: f32,
        zoom: f32,
    ) -> Option<f32>;
    fn premeasure_leaf_blocks(&self, blocks: &[(BlockId, &CustomPayload)], cx: &mut App);
    fn measure_chrome(
        &self,
        shape: BlockShapeKind,
        data: &CustomPayload,
        max_width: f32,
        zoom: f32,
        window: &Window,
    ) -> BlockCallbackResult<Insets>;
    fn render(
        &self,
        context: ErasedBlockRenderContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> BlockCallbackResult<Option<CustomRenderOutput>>;
    fn plain_text(&self, shape: BlockShapeKind, data: &CustomPayload) -> Option<String>;
    fn html(&self, shape: BlockShapeKind, data: &CustomPayload) -> Option<String>;
}

pub(super) struct BlockRendererAdapter<R: BlockRenderer> {
    pub(super) renderer: R,
    cache: TypedPayloadCache<<R::Spec as BlockSpec>::Data>,
}

impl<R: BlockRenderer> BlockRendererAdapter<R> {
    pub(super) fn new(renderer: R) -> Self {
        Self {
            renderer,
            cache: TypedPayloadCache::default(),
        }
    }

    pub(super) fn check_shape(
        &self,
        actual: BlockShapeKind,
    ) -> Result<(), ExtensionDiagnosticKind> {
        let expected = <R::Spec as BlockSpec>::Shape::KIND;
        if actual == expected {
            Ok(())
        } else {
            Err(ExtensionDiagnosticKind::ShapeMismatch { expected, actual })
        }
    }
}

impl<R: BlockRenderer> ErasedBlockRenderer for BlockRendererAdapter<R> {
    fn clear_cache(&self) {
        self.cache.clear();
    }

    fn measure_leaf(
        &self,
        block_id: BlockId,
        data: &CustomPayload,
        max_width: f32,
        zoom: f32,
        window: &Window,
    ) -> BlockCallbackResult<Size> {
        if let Err(detail) = self.check_shape(BlockShapeKind::Leaf) {
            return BlockCallbackResult::Invalid(detail);
        }
        match self.cache.with_resolved(data, |typed| {
            self.renderer.measure_leaf(
                BlockLeafMeasureContext {
                    block_id,
                    data: typed,
                    max_width,
                    zoom,
                },
                window,
            )
        }) {
            Ok(size) => BlockCallbackResult::Ok(size),
            Err(message) => {
                BlockCallbackResult::Invalid(ExtensionDiagnosticKind::InvalidPayload { message })
            }
        }
    }

    fn estimate_leaf_height(
        &self,
        block_id: BlockId,
        data: &CustomPayload,
        max_width: f32,
        zoom: f32,
    ) -> Option<f32> {
        if self.check_shape(BlockShapeKind::Leaf).is_err() {
            return None;
        }
        self.cache
            .with_resolved(data, |typed| {
                self.renderer.estimate_leaf_height(BlockLeafMeasureContext {
                    block_id,
                    data: typed,
                    max_width,
                    zoom,
                })
            })
            .ok()
            .flatten()
    }

    fn premeasure_leaf_blocks(&self, blocks: &[(BlockId, &CustomPayload)], cx: &mut App) {
        if blocks.is_empty() || self.check_shape(BlockShapeKind::Leaf).is_err() {
            return;
        }
        enum ResolvedPayload<'a, T> {
            Borrowed(&'a T),
            Owned(T),
        }
        impl<T> ResolvedPayload<'_, T> {
            fn as_ref(&self) -> &T {
                match self {
                    Self::Borrowed(value) => value,
                    Self::Owned(value) => value,
                }
            }
        }
        let mut owned_entries: Vec<(BlockId, ResolvedPayload<'_, <R::Spec as BlockSpec>::Data>)> =
            Vec::with_capacity(blocks.len());
        for &(block_id, payload) in blocks {
            if let Some(borrowed) = payload.downcast_ref::<<R::Spec as BlockSpec>::Data>() {
                owned_entries.push((block_id, ResolvedPayload::Borrowed(borrowed)));
            } else if let Ok(cloned) = self.cache.with_resolved(payload, Clone::clone) {
                owned_entries.push((block_id, ResolvedPayload::Owned(cloned)));
            }
        }
        if owned_entries.is_empty() {
            return;
        }
        let borrowed_entries: Vec<(BlockId, &<R::Spec as BlockSpec>::Data)> = owned_entries
            .iter()
            .map(|(block_id, entry)| (*block_id, entry.as_ref()))
            .collect();
        self.renderer.premeasure_leaf_blocks(&borrowed_entries, cx);
    }

    fn measure_chrome(
        &self,
        shape: BlockShapeKind,
        data: &CustomPayload,
        max_width: f32,
        zoom: f32,
        window: &Window,
    ) -> BlockCallbackResult<Insets> {
        if let Err(detail) = self.check_shape(shape) {
            return BlockCallbackResult::Invalid(detail);
        }
        match self.cache.with_resolved(data, |typed| {
            self.renderer.measure_chrome(
                BlockChromeMeasureContext {
                    data: typed,
                    max_width,
                    zoom,
                },
                window,
            )
        }) {
            Ok(insets) => BlockCallbackResult::Ok(insets),
            Err(message) => {
                BlockCallbackResult::Invalid(ExtensionDiagnosticKind::InvalidPayload { message })
            }
        }
    }

    fn render(
        &self,
        context: ErasedBlockRenderContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> BlockCallbackResult<Option<CustomRenderOutput>> {
        if let Err(detail) = self.check_shape(context.shape) {
            return BlockCallbackResult::Invalid(detail);
        }
        match self.cache.with_resolved(context.data, |typed| {
            self.renderer.render(
                BlockRenderContext {
                    block_id: context.block_id,
                    kind: context.kind,
                    data: typed,
                    bounds: context.bounds,
                    chrome: context.chrome,
                    zoom: context.zoom,
                    theme: context.theme,
                },
                window,
                cx,
            )
        }) {
            Ok(output) => BlockCallbackResult::Ok(output),
            Err(message) => {
                BlockCallbackResult::Invalid(ExtensionDiagnosticKind::InvalidPayload { message })
            }
        }
    }

    fn plain_text(&self, shape: BlockShapeKind, data: &CustomPayload) -> Option<String> {
        self.check_shape(shape).ok()?;
        self.cache
            .with_resolved(data, |typed| self.renderer.plain_text(typed))
            .ok()?
    }

    fn html(&self, shape: BlockShapeKind, data: &CustomPayload) -> Option<String> {
        self.check_shape(shape).ok()?;
        self.cache
            .with_resolved(data, |typed| self.renderer.html(typed))
            .ok()?
    }
}

pub(crate) trait ErasedInlineRenderer {
    fn clear_cache(&self);
    fn measure(
        &self,
        context: ErasedInlineMeasureContext<'_>,
        window: &Window,
    ) -> InlineCallbackResult<InlineBoxMetrics>;
    fn render(
        &self,
        context: ErasedInlineRenderContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> InlineCallbackResult<Option<CustomRenderOutput>>;
    fn plain_text(&self, data: &CustomPayload) -> Option<String>;
    fn html(&self, data: &CustomPayload) -> Option<String>;
}

pub(super) struct InlineRendererAdapter<R: InlineRenderer> {
    pub(super) renderer: R,
    cache: TypedPayloadCache<<R::Spec as InlineSpec>::Data>,
}

impl<R: InlineRenderer> InlineRendererAdapter<R> {
    pub(super) fn new(renderer: R) -> Self {
        Self {
            renderer,
            cache: TypedPayloadCache::default(),
        }
    }
}

impl<R: InlineRenderer> ErasedInlineRenderer for InlineRendererAdapter<R> {
    fn clear_cache(&self) {
        self.cache.clear();
    }

    fn measure(
        &self,
        context: ErasedInlineMeasureContext<'_>,
        window: &Window,
    ) -> InlineCallbackResult<InlineBoxMetrics> {
        match self.cache.with_resolved(context.data, |typed| {
            self.renderer.measure(
                InlineMeasureContext {
                    block_id: context.block_id,
                    object_id: context.object_id,
                    data: typed,
                    font_size_pt: context.font_size_pt,
                    text_color: context.text_color,
                    zoom: context.zoom,
                },
                window,
            )
        }) {
            Ok(metrics) => InlineCallbackResult::Ok(metrics),
            Err(message) => {
                InlineCallbackResult::Invalid(ExtensionDiagnosticKind::InvalidPayload { message })
            }
        }
    }

    fn render(
        &self,
        context: ErasedInlineRenderContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> InlineCallbackResult<Option<CustomRenderOutput>> {
        match self.cache.with_resolved(context.data, |typed| {
            self.renderer.render(
                InlineRenderContext {
                    block_id: context.block_id,
                    object_id: context.object_id,
                    kind: context.kind,
                    data: typed,
                    bounds: context.bounds,
                    font_size_pt: context.font_size_pt,
                    text_color: context.text_color,
                    zoom: context.zoom,
                    theme: context.theme,
                },
                window,
                cx,
            )
        }) {
            Ok(output) => InlineCallbackResult::Ok(output),
            Err(message) => {
                InlineCallbackResult::Invalid(ExtensionDiagnosticKind::InvalidPayload { message })
            }
        }
    }

    fn plain_text(&self, data: &CustomPayload) -> Option<String> {
        self.cache
            .with_resolved(data, |typed| self.renderer.plain_text(typed))
            .ok()?
    }

    fn html(&self, data: &CustomPayload) -> Option<String> {
        self.cache
            .with_resolved(data, |typed| self.renderer.html(typed))
            .ok()?
    }
}
