use super::*;

/// Direct immediate-mode paint callback invoked for a custom node.
pub type DirectPaintCallback = Box<dyn FnOnce(Bounds<Pixels>, &RichTheme, &mut Window, &mut App)>;

/// Rendering output returned by [`BlockRenderer::render`] or [`InlineRenderer::render`].
#[non_exhaustive]
pub enum CustomRenderOutput {
    /// Hosted interactive GPUI element (including `Entity<V>` views converted with `.into_any_element()`)
    /// laid out and prepainted at the node's computed canvas rectangle.
    Element(AnyElement),
    /// Direct immediate-mode paint callback invoked during element painting.
    DirectPaint(DirectPaintCallback),
}

/// Typed context passed to [`BlockRenderer::measure_leaf`].
pub struct BlockLeafMeasureContext<'measure, T> {
    pub(crate) block_id: BlockId,
    pub(crate) data: &'measure T,
    pub(crate) max_width: f32,
    pub(crate) zoom: f32,
}

impl<'measure, T> BlockLeafMeasureContext<'measure, T> {
    /// Returns the measured block's identifier.
    pub const fn block_id(&self) -> BlockId {
        self.block_id
    }

    /// Borrows the resolved typed payload for this block.
    pub const fn data(&self) -> &'measure T {
        self.data
    }

    /// Returns the available horizontal layout width in logical pixels.
    pub const fn max_width(&self) -> f32 {
        self.max_width
    }

    /// Returns the current document zoom factor.
    pub const fn zoom(&self) -> f32 {
        self.zoom
    }
}

/// Typed context passed to [`BlockRenderer::measure_chrome`].
pub struct BlockChromeMeasureContext<'measure, T> {
    pub(crate) data: &'measure T,
    pub(crate) max_width: f32,
    pub(crate) zoom: f32,
}

impl<'measure, T> BlockChromeMeasureContext<'measure, T> {
    /// Borrows the resolved typed payload for this block.
    pub const fn data(&self) -> &'measure T {
        self.data
    }

    /// Returns the available horizontal layout width in logical pixels.
    pub const fn max_width(&self) -> f32 {
        self.max_width
    }

    /// Returns the current document zoom factor.
    pub const fn zoom(&self) -> f32 {
        self.zoom
    }
}

/// Typed context passed to [`BlockRenderer::render`].
pub struct BlockRenderContext<'render, T> {
    pub(crate) block_id: BlockId,
    pub(crate) kind: &'render str,
    pub(crate) data: &'render T,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) chrome: Insets,
    pub(crate) zoom: f32,
    pub(crate) theme: &'render RichTheme,
}

impl<'render, T> BlockRenderContext<'render, T> {
    /// Returns the rendered block's identifier.
    pub const fn block_id(&self) -> BlockId {
        self.block_id
    }

    /// Returns the block's semantic kind string.
    pub const fn kind(&self) -> &'render str {
        self.kind
    }

    /// Borrows the resolved typed payload for this block.
    pub const fn data(&self) -> &'render T {
        self.data
    }

    /// Returns the block's computed canvas bounds in logical pixels.
    pub const fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// Returns the measured chrome insets around this block.
    pub const fn chrome(&self) -> Insets {
        self.chrome
    }

    /// Returns the current document zoom factor.
    pub const fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Borrows the active [`RichTheme`].
    pub const fn theme(&self) -> &'render RichTheme {
        self.theme
    }
}

/// Typed context passed to [`InlineRenderer::measure`].
pub struct InlineMeasureContext<'measure, T> {
    pub(crate) block_id: Option<BlockId>,
    pub(crate) object_id: InlineObjectId,
    pub(crate) data: &'measure T,
    pub(crate) font_size_pt: f32,
    pub(crate) text_color: RgbaColor,
    pub(crate) zoom: f32,
}

impl<'measure, T> InlineMeasureContext<'measure, T> {
    /// Returns the owning block identifier when known.
    pub const fn block_id(&self) -> Option<BlockId> {
        self.block_id
    }

    /// Returns the inline object's identifier.
    pub const fn object_id(&self) -> InlineObjectId {
        self.object_id
    }

    /// Borrows the resolved typed payload for this inline object.
    pub const fn data(&self) -> &'measure T {
        self.data
    }

    /// Returns the surrounding text font size in typographic points.
    pub const fn font_size_pt(&self) -> f32 {
        self.font_size_pt
    }

    /// Returns the surrounding text color.
    pub const fn text_color(&self) -> RgbaColor {
        self.text_color
    }

    /// Returns the current document zoom factor.
    pub const fn zoom(&self) -> f32 {
        self.zoom
    }
}

/// Typed context passed to [`InlineRenderer::render`].
pub struct InlineRenderContext<'render, T> {
    pub(crate) block_id: BlockId,
    pub(crate) object_id: InlineObjectId,
    pub(crate) kind: &'render str,
    pub(crate) data: &'render T,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) font_size_pt: f32,
    pub(crate) text_color: RgbaColor,
    pub(crate) zoom: f32,
    pub(crate) theme: &'render RichTheme,
}

impl<'render, T> InlineRenderContext<'render, T> {
    /// Returns the owning block's identifier.
    pub const fn block_id(&self) -> BlockId {
        self.block_id
    }

    /// Returns the inline object's identifier.
    pub const fn object_id(&self) -> InlineObjectId {
        self.object_id
    }

    /// Returns the inline object's semantic kind string.
    pub const fn kind(&self) -> &'render str {
        self.kind
    }

    /// Borrows the resolved typed payload for this inline object.
    pub const fn data(&self) -> &'render T {
        self.data
    }

    /// Returns the inline object's computed canvas bounds in logical pixels.
    pub const fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// Returns the surrounding text font size in typographic points.
    pub const fn font_size_pt(&self) -> f32 {
        self.font_size_pt
    }

    /// Returns the surrounding text color.
    pub const fn text_color(&self) -> RgbaColor {
        self.text_color
    }

    /// Returns the current document zoom factor.
    pub const fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Borrows the active [`RichTheme`].
    pub const fn theme(&self) -> &'render RichTheme {
        self.theme
    }
}

/// Typed renderer and clipboard presentation hook bound to a [`BlockSpec`].
pub trait BlockRenderer: 'static {
    /// Model-side block specification identifying the persisted kind, shape, and payload type.
    type Spec: BlockSpec;

    /// Measures a custom leaf block (`block_shape::Leaf`) inside `context.max_width()` pixels.
    fn measure_leaf(
        &self,
        context: BlockLeafMeasureContext<'_, <Self::Spec as BlockSpec>::Data>,
        _window: &Window,
    ) -> Size {
        Size::new(context.max_width(), pt_to_px(44.0, context.zoom()))
    }

    /// Estimates the height (in pixels) of an off-screen custom leaf block (`block_shape::Leaf`)
    /// without requiring a GPUI [`Window`].
    ///
    /// Returning `Some(height)` overrides the default unmeasured height in
    /// [`crate::layout::flow::FlowLayout`] so scrollbar size and scroll anchoring stay accurate
    /// before the block enters the viewport.
    fn estimate_leaf_height(
        &self,
        _context: BlockLeafMeasureContext<'_, <Self::Spec as BlockSpec>::Data>,
    ) -> Option<f32> {
        None
    }

    /// Optionally schedules background dimension pre-measurement for off-screen custom leaf
    /// blocks of this kind while deferring full rendering until viewport entry.
    fn premeasure_leaf_blocks(
        &self,
        _blocks: &[(BlockId, &<Self::Spec as BlockSpec>::Data)],
        _cx: &mut App,
    ) {
    }

    /// Measures chrome insets (in pixels) reserved around a custom text, container, or grid block.
    fn measure_chrome(
        &self,
        context: BlockChromeMeasureContext<'_, <Self::Spec as BlockSpec>::Data>,
        _window: &Window,
    ) -> Insets {
        Insets::xy(
            pt_to_px(12.0, context.zoom()),
            pt_to_px(8.0, context.zoom()),
        )
    }

    /// Produces a hosted GPUI [`AnyElement`] or direct paint callback for a visible custom block.
    ///
    /// Leaf blocks (`block_shape::Leaf`) paint on Layer 4 (foreground). Text, container, and grid
    /// blocks paint on Layer 1 (chrome behind editable text and children).
    fn render(
        &self,
        _context: BlockRenderContext<'_, <Self::Spec as BlockSpec>::Data>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        None
    }

    /// Optional plain-text clipboard presentation for this block.
    fn plain_text(&self, _data: &<Self::Spec as BlockSpec>::Data) -> Option<String> {
        None
    }

    /// Optional HTML clipboard presentation for this block.
    ///
    /// Presentation HTML does not replace the versioned structured fragment used for same-process
    /// rich paste.
    fn html(&self, _data: &<Self::Spec as BlockSpec>::Data) -> Option<String> {
        None
    }
}

/// Typed renderer and clipboard presentation hook bound to an [`InlineSpec`].
pub trait InlineRenderer: 'static {
    /// Model-side inline specification identifying the persisted kind and payload type.
    type Spec: InlineSpec;

    /// Measures a custom inline object using its owning block, object ID, and surrounding text style.
    fn measure(
        &self,
        context: InlineMeasureContext<'_, <Self::Spec as InlineSpec>::Data>,
        _window: &Window,
    ) -> InlineBoxMetrics {
        InlineBoxMetrics::new(
            pt_to_px(72.0, context.zoom()),
            pt_to_px(18.0, context.zoom()),
            InlineVAlign::Middle,
        )
    }

    /// Produces a hosted GPUI [`AnyElement`] or direct paint callback for a visible inline object.
    fn render(
        &self,
        _context: InlineRenderContext<'_, <Self::Spec as InlineSpec>::Data>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        None
    }

    /// Optional plain-text clipboard presentation for this inline object.
    fn plain_text(&self, _data: &<Self::Spec as InlineSpec>::Data) -> Option<String> {
        None
    }

    /// Optional HTML clipboard presentation for this inline object.
    ///
    /// Presentation HTML does not replace the versioned structured fragment used for same-process
    /// rich paste.
    fn html(&self, _data: &<Self::Spec as InlineSpec>::Data) -> Option<String> {
        None
    }
}

/// Bundle of renderers, commands, and queries installed atomically onto a [`RichDocumentView`].
pub trait ExtensionPlugin {
    /// Registers this extension's renderers, commands, and queries on `view`.
    fn install(
        self,
        view: &mut RichDocumentView,
        cx: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError>;
}

/// Namespace within [`ExtensionRegistry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExtensionNamespace {
    Block,
    Inline,
    Command,
    Query,
    Completion,
    SlashCommand,
}

impl fmt::Display for ExtensionNamespace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Block => formatter.write_str("block"),
            Self::Inline => formatter.write_str("inline"),
            Self::Command => formatter.write_str("command"),
            Self::Query => formatter.write_str("query"),
            Self::Completion => formatter.write_str("completion"),
            Self::SlashCommand => formatter.write_str("slash_command"),
        }
    }
}

/// Error returned when registering a block renderer, inline renderer, or extension command fails.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExtensionRegistrationError {
    /// Registration key was empty or whitespace-only.
    EmptyKey { namespace: ExtensionNamespace },
    /// Registration key is reserved for built-in library nodes or commands.
    ReservedKey {
        namespace: ExtensionNamespace,
        key: &'static str,
    },
    /// Registration key is already registered in the same namespace.
    DuplicateKey {
        namespace: ExtensionNamespace,
        key: &'static str,
    },
}

impl fmt::Display for ExtensionRegistrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyKey { namespace } => {
                write!(formatter, "empty registration key in {namespace} namespace")
            }
            Self::ReservedKey { namespace, key } => {
                write!(formatter, "reserved {namespace} registration key '{key}'")
            }
            Self::DuplicateKey { namespace, key } => {
                write!(formatter, "duplicate {namespace} registration key '{key}'")
            }
        }
    }
}

impl std::error::Error for ExtensionRegistrationError {}

/// Identifies a document node associated with an [`ExtensionDiagnostic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExtensionNodeTarget {
    Block {
        block_id: BlockId,
    },
    Inline {
        block_id: BlockId,
        object_id: InlineObjectId,
    },
}

/// Classification of a runtime validation failure on a registered custom node.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExtensionDiagnosticKind {
    /// Node kind is registered, but its structural shape does not match the registered [`BlockSpec`].
    ShapeMismatch {
        expected: BlockShapeKind,
        actual: BlockShapeKind,
    },
    /// Node kind is registered, but its payload failed decoding or held the wrong Rust type.
    InvalidPayload { message: String },
    /// Registered renderer returned non-finite or negative layout metrics.
    InvalidMetrics { message: String },
}

/// Diagnostic emitted when a node matches a registered extension kind but fails validation.
///
/// Unregistered custom kinds fall back silently without producing a diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionDiagnostic {
    pub target: ExtensionNodeTarget,
    pub kind: SharedStr,
    pub detail: ExtensionDiagnosticKind,
}

/// Outcome returned by a read-only extension command handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadCommandOutcome {
    Executed,
    NoOp,
}

/// Read-only context supplied to a read-only extension command handler.
pub struct ReadCommandContext<'document> {
    pub(super) document: &'document Document,
    pub(super) selection: Option<&'document DocumentSelection>,
    pub(super) invalidated_blocks: RefCell<Vec<BlockId>>,
}

impl<'document> ReadCommandContext<'document> {
    pub(crate) fn new(
        document: &'document Document,
        selection: Option<&'document DocumentSelection>,
    ) -> Self {
        Self {
            document,
            selection,
            invalidated_blocks: RefCell::new(Vec::new()),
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

    /// Marks `block_id` for non-mutating layout re-measurement after this read command completes.
    pub fn invalidate_block_layout(&self, block_id: BlockId) {
        let mut blocks = self.invalidated_blocks.borrow_mut();
        if !blocks.contains(&block_id) {
            blocks.push(block_id);
        }
    }

    pub(crate) fn take_invalidated_blocks(&self) -> Vec<BlockId> {
        std::mem::take(&mut *self.invalidated_blocks.borrow_mut())
    }
}

/// Read-only view context supplied to a registered [`ExtensionQuery`] handler.
pub struct QueryContext<'view> {
    pub(super) document: &'view Document,
    pub(super) selection: Option<&'view DocumentSelection>,
    pub(super) policy: InteractionPolicy,
    pub(super) search_state: &'view SearchState,
    pub(super) table_context: Option<ActiveTableContext>,
}
