use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, ExternalPaths, FileDropEvent, InputEvent,
    InteractiveElement, IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, Styled, Window, WindowBounds, WindowOptions, div, point,
    px, size,
};
use gpui_rich::gpui::asset::{ImageAssetError, LoadedAsset, MemoryAssetProvider};
use gpui_rich::gpui::extension::{
    BlockChromeMeasureContext, BlockLeafMeasureContext, BlockRenderContext, BlockRenderer,
    CustomRenderOutput, ExtensionDiagnosticKind, ExtensionNamespace, ExtensionNodeTarget,
    ExtensionRegistrationError, InlineMeasureContext, InlineRenderContext, InlineRenderer,
    ReadCommandOutcome,
};
use gpui_rich::gpui::view::{
    BlockBounds, CanvasDragSource, ConfigChange, CurrentHoverTarget, HoverTarget, Indent, PageDown,
    PageUp, RichDocumentEvent, RichDocumentView, ToolbarState, ViewConfigPatch,
    register_default_keybindings,
};
use gpui_rich::layout::geometry::{Insets, Size};
use gpui_rich::layout::shaper::InlineBoxMetrics;
use gpui_rich::model::anchors::FOOTNOTE_REFERENCE_KIND;
use gpui_rich::model::block::{
    BlockId, BlockKind, BlockNode, BlockShapeKind, BlockSpec, ColumnSpec, Document, TableBlock,
    TableBorderStyle, TableCell, TableRow, block_shape,
};
use gpui_rich::model::clipboard::ClipboardCustomFormatter;
use gpui_rich::model::codec::{DocumentCodec, EncodedDocument, JsonCodec};
use gpui_rich::model::command::{
    CommandDecision, CommandEffectKind, CommandMiddleware, CommandOutcome, CommandResolution, Edit,
    ExtensionCommand, InteractionPolicy, MiddlewareContext, ReadOnly, ResolvedCommand, RichCommand,
};
use gpui_rich::model::decoration::{BlockByteOffset, BlockByteRange, InlineDecorationStyle};
use gpui_rich::model::inline::{
    ChipKind, ImageAssetId, InlineContent, InlineObject, InlineObjectId, InlineSpec, InlineVAlign,
};
use gpui_rich::model::selection::{Affinity, DocPos, DocumentSelection};
use gpui_rich::model::style::{BlockStyle, InlineStyle, RgbaColor};
use gpui_rich::model::transaction::{Step, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StatusBadgeData {
    label: String,
    tone: String,
}

struct StatusBadgeSpec;

impl InlineSpec for StatusBadgeSpec {
    const KIND: &'static str = "acme.status_badge";
    type Data = StatusBadgeData;
}

struct StatusBadgeRenderer;

impl InlineRenderer for StatusBadgeRenderer {
    type Spec = StatusBadgeSpec;

    fn measure(
        &self,
        context: InlineMeasureContext<'_, StatusBadgeData>,
        _window: &Window,
    ) -> InlineBoxMetrics {
        let zoom = context.zoom();
        InlineBoxMetrics::new(
            ((context.data().label.len() as f32) * 7.0 + 16.0) * zoom,
            18.0 * zoom,
            InlineVAlign::Middle,
        )
    }

    fn render(
        &self,
        context: InlineRenderContext<'_, StatusBadgeData>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        Some(CustomRenderOutput::Element(
            div().child(context.data().label.clone()).into_any_element(),
        ))
    }

    fn plain_text(&self, data: &StatusBadgeData) -> Option<String> {
        Some(format!("[{}]", data.label))
    }

    // Intentionally omits any `data-gpui-rich-*` extension markers so same-process rich paste
    // must rely on the versioned structured fragment rather than HTML scraping.
    fn html(&self, data: &StatusBadgeData) -> Option<String> {
        Some(format!("<span>{}</span>", data.label))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct TagPillData {
    tag: String,
}

struct TagPillSpec;

impl InlineSpec for TagPillSpec {
    const KIND: &'static str = "acme.tag_pill";
    type Data = TagPillData;
}

struct TagPillRenderer;

impl InlineRenderer for TagPillRenderer {
    type Spec = TagPillSpec;

    fn measure(
        &self,
        context: InlineMeasureContext<'_, TagPillData>,
        _window: &Window,
    ) -> InlineBoxMetrics {
        let zoom = context.zoom();
        InlineBoxMetrics::new(48.0 * zoom, 18.0 * zoom, InlineVAlign::Middle)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CalloutData {
    title: String,
}

struct CalloutSpec;

impl BlockSpec for CalloutSpec {
    const KIND: &'static str = "acme.callout";
    type Shape = block_shape::Container;
    type Data = CalloutData;
}

struct CalloutRenderer;

impl BlockRenderer for CalloutRenderer {
    type Spec = CalloutSpec;

    fn measure_chrome(
        &self,
        context: BlockChromeMeasureContext<'_, CalloutData>,
        _window: &Window,
    ) -> Insets {
        let zoom = context.zoom();
        Insets::xy(12.0 * zoom, 8.0 * zoom)
    }

    fn render(
        &self,
        _context: BlockRenderContext<'_, CalloutData>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        Some(CustomRenderOutput::DirectPaint(Box::new(
            |_bounds, _theme, _window, _cx| {},
        )))
    }
}

// Intentionally shares the exact `KIND` string with `StatusBadgeSpec` to verify namespace separation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SameNameBlockData {
    caption: String,
}

struct SameNameBlockSpec;

impl BlockSpec for SameNameBlockSpec {
    const KIND: &'static str = "acme.status_badge";
    type Shape = block_shape::Leaf;
    type Data = SameNameBlockData;
}

struct SameNameBlockRenderer;

impl BlockRenderer for SameNameBlockRenderer {
    type Spec = SameNameBlockSpec;

    fn measure_leaf(
        &self,
        context: BlockLeafMeasureContext<'_, SameNameBlockData>,
        _window: &Window,
    ) -> Size {
        let zoom = context.zoom();
        Size::new(context.max_width().min(180.0 * zoom), 36.0 * zoom)
    }
}

struct ReservedBlockSpec;

impl BlockSpec for ReservedBlockSpec {
    const KIND: &'static str = "paragraph";
    type Shape = block_shape::Leaf;
    type Data = SameNameBlockData;
}

struct ReservedBlockRenderer;

impl BlockRenderer for ReservedBlockRenderer {
    type Spec = ReservedBlockSpec;
}

struct ReservedInlineSpec;

impl InlineSpec for ReservedInlineSpec {
    const KIND: &'static str = FOOTNOTE_REFERENCE_KIND;
    type Data = TagPillData;
}

struct ReservedInlineRenderer;

impl InlineRenderer for ReservedInlineRenderer {
    type Spec = ReservedInlineSpec;
}

#[derive(Debug)]
struct RenameBadge {
    block_id: BlockId,
    object_id: InlineObjectId,
    new_label: String,
}

impl ExtensionCommand for RenameBadge {
    const ID: &'static str = "acme.badge.rename";
    type Effect = Edit;
}

// Same ID as `RenameBadge` with a different Rust type to test `MismatchedCommandType`.
#[derive(Debug)]
struct WrongTypeRenameBadge;

impl ExtensionCommand for WrongTypeRenameBadge {
    const ID: &'static str = "acme.badge.rename";
    type Effect = Edit;
}

#[derive(Debug)]
struct UnregisteredBadgeCommand;

impl ExtensionCommand for UnregisteredBadgeCommand {
    const ID: &'static str = "acme.badge.unregistered";
    type Effect = ReadOnly;
}

#[derive(Debug)]
struct CountBadges;

impl ExtensionCommand for CountBadges {
    const ID: &'static str = "acme.badge.count";
    type Effect = ReadOnly;
}

#[derive(Debug)]
struct ReserveOnlyEdit;

impl ExtensionCommand for ReserveOnlyEdit {
    const ID: &'static str = "acme.badge.reserve_only";
    type Effect = Edit;
}

gpui_kit::actions!(acme_extension_tests, [RenameFirstBadge]);

struct ConsumerHost {
    view: Entity<RichDocumentView>,
    target: Rc<RefCell<Option<(BlockId, InlineObjectId, String)>>>,
}

impl Render for ConsumerHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.view.clone();
        let target = Rc::clone(&self.target);
        div()
            .size_full()
            .on_action(
                cx.listener(move |_this, _action: &RenameFirstBadge, _window, cx| {
                    if let Some((target_block, target_object, next_label)) = target.borrow().clone()
                    {
                        view.update(cx, |document_view, cx| {
                            document_view.dispatch_extension_command(
                                RenameBadge {
                                    block_id: target_block,
                                    object_id: target_object,
                                    new_label: next_label,
                                },
                                cx,
                            );
                        });
                    }
                }),
            )
            .child(self.view.clone())
    }
}

fn find_first_badge(document: &Document) -> Option<(BlockId, InlineObjectId, StatusBadgeData)> {
    for block in document.collect_leaf_blocks() {
        let Some(inline) = block.kind().inline_content() else {
            continue;
        };
        for entry in &inline.objects {
            if let Ok(data) = entry.object.read_data::<StatusBadgeSpec>() {
                return Some((block.id(), entry.id, data.into_owned()));
            }
        }
    }
    None
}

fn configure_badge_commands(
    view: &mut RichDocumentView,
    rename_planner_calls: Arc<AtomicUsize>,
    read_calls: Arc<AtomicUsize>,
) {
    let planner_calls = Arc::clone(&rename_planner_calls);
    view.register_edit_command::<RenameBadge>(move |command, context| {
        planner_calls.fetch_add(1, Ordering::SeqCst);
        let block = context.document().find_block(command.block_id)?;
        let inline = block.kind().inline_content()?;
        let existing = inline
            .objects
            .iter()
            .find(|entry| entry.id == command.object_id)?;
        let mut updated = existing
            .object
            .read_data::<StatusBadgeSpec>()
            .ok()?
            .into_owned();
        updated.label = command.new_label.clone();
        let step = Step::update_inline_data::<StatusBadgeSpec>(
            command.block_id,
            command.object_id,
            updated,
        );
        Some(Transaction::new(vec![step]))
    })
    .expect("register RenameBadge");

    let count_calls = Arc::clone(&read_calls);
    view.register_read_command::<CountBadges>(move |_command, context| {
        count_calls.fetch_add(1, Ordering::SeqCst);
        if find_first_badge(context.document()).is_some() {
            ReadCommandOutcome::Executed
        } else {
            ReadCommandOutcome::NoOp
        }
    })
    .expect("register CountBadges");

    view.register_edit_command::<ReserveOnlyEdit>(|_command, context| {
        let _reserved = context.reserve_block_id();
        None
    })
    .expect("register ReserveOnlyEdit");
}

struct TestCommandMiddleware {
    replace_count_with_rename: Rc<RefCell<Option<RenameBadge>>>,
}

impl CommandMiddleware for TestCommandMiddleware {
    fn before_command(
        &mut self,
        command: &ResolvedCommand<'_>,
        _context: &MiddlewareContext<'_>,
    ) -> CommandDecision {
        if let Some(rename) = command.args::<RenameBadge>()
            && rename.new_label == "FORBIDDEN"
        {
            return CommandDecision::Cancel;
        }
        if command.args::<CountBadges>().is_some()
            && let Some(replacement) = self.replace_count_with_rename.borrow().as_ref()
        {
            return CommandDecision::Replace(Box::new(RichCommand::extension(RenameBadge {
                block_id: replacement.block_id,
                object_id: replacement.object_id,
                new_label: replacement.new_label.clone(),
            })));
        }
        CommandDecision::Continue
    }
}

static DECODE_COUNTER: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct CountingPayload {
    title: String,
}

impl<'de> Deserialize<'de> for CountingPayload {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Raw {
            title: String,
        }
        DECODE_COUNTER.fetch_add(1, Ordering::SeqCst);
        let raw = Raw::deserialize(deserializer)?;
        Ok(Self { title: raw.title })
    }
}

struct CountingLeafSpec;

impl BlockSpec for CountingLeafSpec {
    const KIND: &'static str = "acme.counting_leaf";
    type Shape = block_shape::Leaf;
    type Data = CountingPayload;
}

struct CountingLeafRenderer;

impl BlockRenderer for CountingLeafRenderer {
    type Spec = CountingLeafSpec;

    fn measure_leaf(
        &self,
        context: BlockLeafMeasureContext<'_, CountingPayload>,
        _window: &Window,
    ) -> Size {
        Size::new(
            (context.data().title.len() as f32 * 8.0).min(context.max_width()),
            32.0 * context.zoom(),
        )
    }

    fn render(
        &self,
        context: BlockRenderContext<'_, CountingPayload>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CustomRenderOutput> {
        Some(CustomRenderOutput::Element(
            div().child(context.data().title.clone()).into_any_element(),
        ))
    }

    fn plain_text(&self, data: &CountingPayload) -> Option<String> {
        Some(data.title.clone())
    }
}

struct RecordingDecorator {
    visited_blocks: Arc<Mutex<Vec<BlockId>>>,
}

impl gpui_rich::model::decoration::DecorationProvider for RecordingDecorator {
    fn collect_decorations(
        &self,
        context: &gpui_rich::model::decoration::DecorationContext<'_>,
        writer: &mut gpui_rich::model::decoration::DecorationWriter<'_>,
    ) {
        if let Ok(mut visited) = self.visited_blocks.lock() {
            visited.push(context.block.id());
        }
        let len = context
            .block
            .kind()
            .inline_content()
            .map(|inline| inline.len())
            .unwrap_or(0);
        if len > 0 {
            let _ = writer.push_inline(
                BlockByteRange::new(BlockByteOffset::new(0), BlockByteOffset::new(len.min(4))),
                InlineDecorationStyle::new().with_background(RgbaColor::rgb(255, 250, 180)),
            );
        }
    }
}

fn fixed_window_options(width: f32, height: f32) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(width), px(height)),
        ))),
        show: false,
        focus: false,
        ..WindowOptions::default()
    }
}

fn draw_window(window: gpui_kit::AnyWindowHandle, cx: &mut App) {
    window
        .update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("draw window");
}

#[path = "extension_type_safety/badge_policy.rs"]
mod badge_policy;
use badge_policy::verify_two_views_badge_policy_middleware_and_clipboard;

#[path = "extension_type_safety/registry_and_mermaid.rs"]
mod registry_and_mermaid;
use registry_and_mermaid::{
    verify_large_table_decoration_culling, verify_mermaid_extension_commands_and_policy,
    verify_payload_cache_unknown_fields_and_diagnostics, verify_source_preserving_editing,
};

#[path = "extension_type_safety/source_editing.rs"]
mod source_editing;
use source_editing::{verify_markdown_paragraph_editing, verify_nested_source_mapping};

#[path = "extension_type_safety/source_projection_and_table.rs"]
mod source_projection_and_table;
use source_projection_and_table::verify_markdown_source_projection;

#[path = "extension_type_safety/canvas_and_input.rs"]
mod canvas_and_input;
use canvas_and_input::{
    verify_canvas_reorder_and_native_drop, verify_markdown_code_fence_completion,
    verify_range_commits_are_atomic, verify_reversible_input_rules,
};

#[path = "extension_type_safety/extension_scenarios.rs"]
mod extension_scenarios;
