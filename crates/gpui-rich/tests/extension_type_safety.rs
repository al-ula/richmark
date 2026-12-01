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

fn verify_two_views_badge_policy_middleware_and_clipboard(cx: &mut App) {
    let mut source_doc = Document::new();
    let paragraph_id =
        source_doc.add_paragraph(InlineContent::plain("Before "), BlockStyle::default());
    let mut callout_child = InlineContent::plain("Inside callout");
    callout_child.push_object(
        InlineObject::custom::<TagPillSpec>(TagPillData {
            tag: "v2".to_owned(),
        }),
        InlineStyle::default(),
    );
    let child_block = BlockNode::new(
        source_doc.alloc_block_id(),
        BlockKind::paragraph(callout_child),
        BlockStyle::default(),
    );
    source_doc.add_container_block::<CalloutSpec>(
        CalloutData {
            title: "Note".to_owned(),
        },
        vec![child_block],
    );
    source_doc.add_leaf_block::<SameNameBlockSpec>(SameNameBlockData {
        caption: "Shared spelling".to_owned(),
    });
    source_doc.add_paragraph(InlineContent::plain("After"), BlockStyle::default());

    let mut dest_doc = Document::new();
    let dest_para = dest_doc.add_paragraph(InlineContent::empty(), BlockStyle::default());

    let rename_calls = Arc::new(AtomicUsize::new(0));
    let read_calls = Arc::new(AtomicUsize::new(0));
    let replace_slot: Rc<RefCell<Option<RenameBadge>>> = Rc::new(RefCell::new(None));
    type CommandEventLog =
        Rc<RefCell<Vec<(String, CommandEffectKind, CommandResolution, CommandOutcome)>>>;
    let events: CommandEventLog = Rc::new(RefCell::new(Vec::new()));
    let mutations = Arc::new(AtomicUsize::new(0));

    let rename_target: Rc<RefCell<Option<(BlockId, InlineObjectId, String)>>> =
        Rc::new(RefCell::new(None));
    let rename_target_for_host = Rc::clone(&rename_target);
    let rename_for_build = Arc::clone(&rename_calls);
    let read_for_build = Arc::clone(&read_calls);
    let replace_for_build = Rc::clone(&replace_slot);
    let view_one_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> = Rc::new(RefCell::new(None));
    let view_one_capture = Rc::clone(&view_one_slot);
    let (window_one, _host_one) = gpui_kit::open_window(
        fixed_window_options(640.0, 480.0),
        cx,
        move |_window, cx| {
            let view = cx.new(|cx| {
                let mut view = RichDocumentView::new(source_doc, cx);
                view.configure(
                    ViewConfigPatch::new()
                        .with_policy(ConfigChange::Set(InteractionPolicy::editable())),
                    cx,
                );
                view.register_inline_renderer(StatusBadgeRenderer, cx)
                    .expect("register StatusBadgeRenderer");
                view.register_inline_renderer(TagPillRenderer, cx)
                    .expect("register TagPillRenderer");
                view.register_block_renderer(CalloutRenderer, cx)
                    .expect("register CalloutRenderer");
                view.register_block_renderer(SameNameBlockRenderer, cx)
                    .expect("same spelling in block namespace must not collide with inline");

                assert!(matches!(
                    view.register_inline_renderer(StatusBadgeRenderer, cx),
                    Err(ExtensionRegistrationError::DuplicateKey {
                        namespace: ExtensionNamespace::Inline,
                        ..
                    })
                ));
                assert!(matches!(
                    view.register_block_renderer(ReservedBlockRenderer, cx),
                    Err(ExtensionRegistrationError::ReservedKey {
                        namespace: ExtensionNamespace::Block,
                        ..
                    })
                ));
                assert!(matches!(
                    view.register_inline_renderer(ReservedInlineRenderer, cx),
                    Err(ExtensionRegistrationError::ReservedKey {
                        namespace: ExtensionNamespace::Inline,
                        ..
                    })
                ));

                configure_badge_commands(&mut view, rename_for_build, read_for_build);
                view.add_middleware(TestCommandMiddleware {
                    replace_count_with_rename: replace_for_build,
                });
                view
            });
            *view_one_capture.borrow_mut() = Some(view.clone());
            cx.new(|_| ConsumerHost {
                view,
                target: rename_target_for_host,
            })
        },
    )
    .expect("open window one");
    let view_one = view_one_slot.borrow().clone().expect("view one entity");

    let events_for_sub = Rc::clone(&events);
    let mutations_for_sub = Arc::clone(&mutations);
    cx.subscribe(&view_one, move |_view, event, _cx| match event {
        RichDocumentEvent::CommandExecuted {
            command_id,
            effect,
            resolution,
            outcome,
            ..
        } => {
            events_for_sub.borrow_mut().push((
                (*command_id).to_owned(),
                *effect,
                *resolution,
                *outcome,
            ));
        }
        RichDocumentEvent::DocumentMutated { .. } => {
            mutations_for_sub.fetch_add(1, Ordering::SeqCst);
        }
        _ => {}
    })
    .detach();

    // Insert a StatusBadgeSpec inline object at the end of the first paragraph and render it.
    let badge_object_id = view_one.update(cx, |view, cx| {
        let end_offset = view
            .document()
            .find_block(paragraph_id)
            .and_then(|block| block.kind().inline_content())
            .map(|inline| inline.len())
            .unwrap_or(0);
        let pos = DocPos::top_level(paragraph_id, end_offset);
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                pos,
                Affinity::Downstream,
            )))),
            cx,
        );
        let insert_outcome = view.dispatch_command(
            RichCommand::InsertInlineObject(InlineObject::custom::<StatusBadgeSpec>(
                StatusBadgeData {
                    label: "Draft".to_owned(),
                    tone: "info".to_owned(),
                },
            )),
            cx,
        );
        assert_eq!(insert_outcome, CommandOutcome::Executed);
        find_first_badge(view.document())
            .expect("inserted status badge")
            .1
    });

    draw_window(window_one, cx);

    // Consumer GPUI action renames the badge through the user dispatch path.
    *rename_target.borrow_mut() = Some((paragraph_id, badge_object_id, "Approved".to_owned()));
    window_one
        .update(cx, |_, window, cx| {
            let focus = view_one.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
            focus.dispatch_action(&RenameFirstBadge, window, cx);
        })
        .expect("dispatch RenameFirstBadge action");

    let (renamed_label, renamed_id) = {
        let view = view_one.read(cx);
        let (_, id, data) = find_first_badge(view.document()).expect("renamed badge");
        (data.label, id)
    };
    assert_eq!(renamed_label, "Approved");
    assert_eq!(renamed_id, badge_object_id);
    assert_eq!(rename_calls.load(Ordering::SeqCst), 1);

    // Undo restores "Draft", redo reapplies "Approved".
    view_one.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
    });
    assert_eq!(
        find_first_badge(view_one.read(cx).document())
            .expect("undone badge")
            .2
            .label,
        "Draft"
    );

    view_one.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Redo, cx),
            CommandOutcome::Executed
        );
    });
    assert_eq!(
        find_first_badge(view_one.read(cx).document())
            .expect("redone badge")
            .2
            .label,
        "Approved"
    );

    // Reservation without returning a transaction must be a NoOp without mutating or adding history.
    let mutations_before_reserve = mutations.load(Ordering::SeqCst);
    view_one.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(ReserveOnlyEdit, cx),
            CommandOutcome::NoOp
        );
    });
    assert_eq!(mutations.load(Ordering::SeqCst), mutations_before_reserve);

    // Unregistered and mismatched-type extension commands report distinct outcomes.
    view_one.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(UnregisteredBadgeCommand, cx),
            CommandOutcome::UnregisteredCommand
        );
        assert_eq!(
            view.dispatch_extension_command(WrongTypeRenameBadge, cx),
            CommandOutcome::MismatchedCommandType
        );
    });

    // Middleware cancels forbidden rename args using checked `args::<RenameBadge>()`.
    let calls_before_cancel = rename_calls.load(Ordering::SeqCst);
    view_one.update(cx, |view, cx| {
        let outcome = view.dispatch_extension_command(
            RenameBadge {
                block_id: paragraph_id,
                object_id: badge_object_id,
                new_label: "FORBIDDEN".to_owned(),
            },
            cx,
        );
        assert_eq!(outcome, CommandOutcome::Cancelled);
    });
    assert_eq!(rename_calls.load(Ordering::SeqCst), calls_before_cancel);

    // Read-only mode blocks edit commands BEFORE invoking the planner, even when a ReadOnly
    // command is replaced with an Edit command by middleware.
    view_one.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::viewer())),
            cx,
        );
        let direct_outcome = view.dispatch_extension_command(
            RenameBadge {
                block_id: paragraph_id,
                object_id: badge_object_id,
                new_label: "Blocked".to_owned(),
            },
            cx,
        );
        assert_eq!(direct_outcome, CommandOutcome::RejectedReadOnly);
    });
    assert_eq!(rename_calls.load(Ordering::SeqCst), calls_before_cancel);

    *replace_slot.borrow_mut() = Some(RenameBadge {
        block_id: paragraph_id,
        object_id: badge_object_id,
        new_label: "ReplacedEdit".to_owned(),
    });
    view_one.update(cx, |view, cx| {
        let replaced_outcome = view.dispatch_extension_command(CountBadges, cx);
        assert_eq!(replaced_outcome, CommandOutcome::RejectedReadOnly);
    });
    assert_eq!(rename_calls.load(Ordering::SeqCst), calls_before_cancel);
    assert_eq!(read_calls.load(Ordering::SeqCst), 0);
    *replace_slot.borrow_mut() = None;

    // Verify completion event recorded the resolved replacement command identity and effect.
    {
        let recorded_events = events.borrow();
        let last_event = recorded_events.last().expect("CommandExecuted event");
        assert_eq!(last_event.0, RenameBadge::ID);
        assert_eq!(last_event.1, CommandEffectKind::Edit);
        assert_eq!(last_event.2, CommandResolution::RegisteredExtension);
        assert_eq!(last_event.3, CommandOutcome::RejectedReadOnly);
    }

    // Copy from View 1 and paste into View 2; HTML formatter has no markers, so the structured
    // clipboard fragment must preserve the badge, callout, tag pill, and same-name leaf block.
    let copied_item = view_one.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::editable())),
            cx,
        );
        assert_eq!(
            view.dispatch_command(RichCommand::SelectAll, cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.dispatch_command(RichCommand::CopySelection, cx),
            CommandOutcome::Executed
        );
        view.clipboard_item_for_selection()
            .expect("clipboard item for selection")
    });

    // Confirm the HTML presentation in metadata omits extension markers while carrying the badge label.
    let metadata_json: serde_json::Value = serde_json::from_str(
        copied_item
            .metadata()
            .expect("clipboard item carries metadata"),
    )
    .expect("valid metadata json");
    let html_meta = metadata_json
        .get("gpui_rich_html")
        .and_then(serde_json::Value::as_str)
        .expect("html metadata");
    assert!(
        !html_meta.contains("data-gpui-rich-custom-inline=\"acme.status_badge\""),
        "badge HTML formatter intentionally omits extension markers: {html_meta}"
    );
    assert!(html_meta.contains("<span>Approved</span>"));

    let (window_two, view_two) = gpui_kit::open_window(
        fixed_window_options(640.0, 480.0),
        cx,
        move |_window, cx| {
            cx.new(|cx| {
                let mut view = RichDocumentView::new(dest_doc, cx);
                view.configure(
                    ViewConfigPatch::new()
                        .with_policy(ConfigChange::Set(InteractionPolicy::editable())),
                    cx,
                );
                view.register_inline_renderer(StatusBadgeRenderer, cx)
                    .expect("register StatusBadgeRenderer on view two");
                view.register_inline_renderer(TagPillRenderer, cx)
                    .expect("register TagPillRenderer on view two");
                view.register_block_renderer(CalloutRenderer, cx)
                    .expect("register CalloutRenderer on view two");
                view.register_block_renderer(SameNameBlockRenderer, cx)
                    .expect("register SameNameBlockRenderer on view two");
                view
            })
        },
    )
    .expect("open window two");

    view_two.update(cx, |view, cx| {
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                DocPos::top_level(dest_para, 0),
                Affinity::Downstream,
            )))),
            cx,
        );
        assert_eq!(
            view.paste_clipboard_item(&copied_item, false, cx),
            CommandOutcome::Executed
        );
    });
    draw_window(window_two, cx);

    let view_two_ref = view_two.read(cx);
    let (_, _, pasted_badge) = find_first_badge(view_two_ref.document())
        .expect("structured paste preserved status badge despite stripped HTML");
    assert_eq!(pasted_badge.label, "Approved");
    assert_eq!(pasted_badge.tone, "info");
    assert!(
        view_two_ref
            .document()
            .blocks()
            .iter()
            .any(|block| block.read_data::<CalloutSpec>().is_ok()),
        "structured paste preserved custom callout container"
    );
    assert!(
        view_two_ref
            .document()
            .blocks()
            .iter()
            .any(|block| block.read_data::<SameNameBlockSpec>().is_ok()),
        "structured paste preserved custom leaf block"
    );

    // Plain-text paste must ignore private structured metadata.
    let mut plain_doc = Document::new();
    let plain_para = plain_doc.add_paragraph(InlineContent::empty(), BlockStyle::default());
    let (window_three, view_three) = gpui_kit::open_window(
        fixed_window_options(640.0, 480.0),
        cx,
        move |_window, cx| {
            cx.new(|cx| {
                let mut view = RichDocumentView::new(plain_doc, cx);
                view.configure(
                    ViewConfigPatch::new()
                        .with_policy(ConfigChange::Set(InteractionPolicy::editable())),
                    cx,
                );
                view
            })
        },
    )
    .expect("open window three");

    view_three.update(cx, |view, cx| {
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                DocPos::top_level(plain_para, 0),
                Affinity::Downstream,
            )))),
            cx,
        );
        assert_eq!(
            view.paste_clipboard_item(&copied_item, true, cx),
            CommandOutcome::Executed
        );
    });
    draw_window(window_three, cx);

    assert!(
        find_first_badge(view_three.read(cx).document()).is_none(),
        "plain-text paste must ignore private structured clipboard metadata"
    );
}

fn verify_payload_cache_unknown_fields_and_diagnostics(cx: &mut App) {
    DECODE_COUNTER.store(0, Ordering::SeqCst);

    // Construct a persisted JSON document containing:
    // 1. Valid raw payload with an extra unknown future field
    // 2. Corrupt payload for the same registered kind
    // 3. Wrong shape (Container instead of Leaf) for the same registered kind
    // 4. Unregistered custom leaf kind
    let mut template = Document::new();
    let valid_raw_id = template.add_leaf_block::<CountingLeafSpec>(CountingPayload {
        title: "placeholder".to_owned(),
    });
    let corrupt_registered_id = template.add_leaf_block::<CountingLeafSpec>(CountingPayload {
        title: "placeholder".to_owned(),
    });
    let wrong_shape_registered_id = template.add_container_block::<CalloutSpec>(
        CalloutData {
            title: "placeholder".to_owned(),
        },
        vec![],
    );
    let unregistered_id = template.add_leaf_block::<SameNameBlockSpec>(SameNameBlockData {
        caption: "placeholder".to_owned(),
    });

    let mut document_json: serde_json::Value = serde_json::from_str(
        JsonCodec
            .encode(&template)
            .expect("encode template")
            .as_str(),
    )
    .expect("parse template json");
    let blocks = document_json
        .pointer_mut("/document/blocks")
        .and_then(serde_json::Value::as_array_mut)
        .expect("blocks array");
    blocks[0]["kind"]["Leaf"]["data"] = json!({
        "title": "Cached",
        "unknown_future_field": 42
    });
    blocks[1]["kind"]["Leaf"]["data"] = json!({ "wrong_field": true });
    blocks[2]["kind"]["Container"]["kind"] = json!(CountingLeafSpec::KIND);
    blocks[2]["kind"]["Container"]["data"] = json!({ "title": "WrongShape" });
    blocks[3]["kind"]["Leaf"]["kind"] = json!("acme.unregistered_widget");
    blocks[3]["kind"]["Leaf"]["data"] = json!({ "anything": [1, 2, 3] });

    let document = JsonCodec
        .decode(&EncodedDocument::from_raw(document_json.to_string()))
        .expect("decode persisted JSON document");

    let view_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> = Rc::new(RefCell::new(None));
    let view_capture = Rc::clone(&view_slot);
    let window = cx
        .open_window(fixed_window_options(640.0, 480.0), move |_window, cx| {
            let view = cx.new(|cx| {
                let mut view = RichDocumentView::new(document, cx);
                view.register_block_renderer(CountingLeafRenderer, cx)
                    .expect("register CountingLeafRenderer");
                view
            });
            *view_capture.borrow_mut() = Some(view.clone());
            view
        })
        .expect("open diagnostics window");
    let view = view_slot.borrow().clone().expect("diagnostics view");

    draw_window(window.into(), cx);

    let view_ref = view.read(cx);
    let block = view_ref
        .document()
        .find_block(valid_raw_id)
        .expect("valid block");
    let BlockKind::Leaf { kind, data } = &block.kind() else {
        panic!("expected BlockKind::Leaf");
    };
    let clipboard_plain = view_ref
        .extensions()
        .plain_text_block(BlockShapeKind::Leaf, kind, data);
    assert_eq!(clipboard_plain.as_deref(), Some("Cached"));

    // Valid raw block decoded once across measure, render, and clipboard; corrupt raw block
    // attempted decode once and cached its error. Wrong-shape block never decoded.
    assert_eq!(DECODE_COUNTER.load(Ordering::SeqCst), 2);

    let exported = view_ref
        .query(gpui_rich::model::query::ExportDocument(&JsonCodec))
        .expect("export json");
    assert!(exported.as_str().contains("\"unknown_future_field\": 42"));

    let diagnostics = view_ref.query(gpui_rich::gpui::view::ExtensionDiagnostics);
    assert!(
        !diagnostics.iter().any(|diagnostic| matches!(
            diagnostic.target,
            ExtensionNodeTarget::Block { block_id } if block_id == unregistered_id
        )),
        "unregistered kind must not produce a diagnostic"
    );
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.target
            == ExtensionNodeTarget::Block {
                block_id: corrupt_registered_id,
            }
            && matches!(
                diagnostic.detail,
                ExtensionDiagnosticKind::InvalidPayload { .. }
            )
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.target
            == ExtensionNodeTarget::Block {
                block_id: wrong_shape_registered_id,
            }
            && matches!(
                diagnostic.detail,
                ExtensionDiagnosticKind::ShapeMismatch {
                    expected: BlockShapeKind::Leaf,
                    actual: BlockShapeKind::Container,
                }
            )
    }));
}

fn verify_large_table_decoration_culling(cx: &mut App) {
    let mut document = Document::new();
    let mut rows = Vec::new();
    let mut first_row_cell_block = None;
    let mut last_row_cell_block = None;

    for row_index in 0..80 {
        let cell_id = document.alloc_block_id();
        let cell_block_id = document.alloc_block_id();
        if row_index == 0 {
            first_row_cell_block = Some(cell_block_id);
        }
        if row_index == 79 {
            last_row_cell_block = Some(cell_block_id);
        }
        let cell_paragraph = BlockNode::new(
            cell_block_id,
            BlockKind::paragraph(InlineContent::plain(format!(
                "Table row {row_index} content"
            ))),
            BlockStyle::default(),
        );
        rows.push(TableRow {
            cells: vec![TableCell::simple(cell_id, vec![cell_paragraph])],
            is_header: row_index == 0,
        });
    }
    let table_id = document.alloc_block_id();
    document.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Ratio(1.0)],
            column_kinds: std::collections::BTreeMap::new(),
            rows,
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));

    let visited_blocks = Arc::new(Mutex::new(Vec::new()));
    let visited_for_provider = Arc::clone(&visited_blocks);

    let window = cx
        .open_window(fixed_window_options(640.0, 240.0), move |_window, cx| {
            cx.new(|cx| {
                RichDocumentView::new(document, cx).with_decoration_provider(RecordingDecorator {
                    visited_blocks: visited_for_provider,
                })
            })
        })
        .expect("open table window");

    draw_window(window.into(), cx);

    let visited = visited_blocks.lock().expect("visited lock");
    let first_id = first_row_cell_block.expect("first cell block id");
    let last_id = last_row_cell_block.expect("last cell block id");
    assert!(
        visited.contains(&first_id),
        "visible top table cell must be passed to decoration providers"
    );
    assert!(
        !visited.contains(&last_id),
        "off-screen bottom table cell must be culled before invoking decoration providers"
    );
}

fn verify_mermaid_extension_commands_and_policy(cx: &mut App) {
    use gpui_rich::gpui::extensions::mermaid::MermaidExtension;
    use gpui_rich::model::extensions::mermaid::{
        InsertMermaidDiagram, MermaidBackend, MermaidBlockStatusQuery, MermaidRenderError,
        MermaidSpec, MermaidSvg, MermaidThemePalette, MermaidViewMode, SetMermaidCaption,
        SetMermaidViewMode, ToggleMermaidViewMode, UpdateMermaidSource,
    };

    struct StubMermaidBackend;

    impl MermaidBackend for StubMermaidBackend {
        fn render_svg(
            &self,
            source: &str,
            _palette: &MermaidThemePalette,
        ) -> Result<MermaidSvg, MermaidRenderError> {
            if source.trim().is_empty() {
                return Err(MermaidRenderError::new("empty"));
            }
            Ok(MermaidSvg::from_svg_with_fallback(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><rect width="200" height="100" fill="#4f46e5"/></svg>"##,
                200.0,
                100.0,
            ))
        }
    }

    let mut document = Document::new();
    document.add_paragraph(InlineContent::plain("Intro"), BlockStyle::default());

    let view_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> = Rc::new(RefCell::new(None));
    let view_capture = Rc::clone(&view_slot);
    let (window, _) = gpui_kit::open_window(
        fixed_window_options(640.0, 480.0),
        cx,
        move |_window, cx| {
            let view = cx.new(|cx| {
                let mut view = RichDocumentView::new(document, cx);
                view.configure(
                    ViewConfigPatch::new()
                        .with_policy(ConfigChange::Set(InteractionPolicy::editable())),
                    cx,
                );
                view.install_mermaid_with(MermaidExtension::with_backend(StubMermaidBackend), cx)
                    .expect("install mermaid extension");
                view
            });
            *view_capture.borrow_mut() = Some(view.clone());
            view
        },
    )
    .expect("open mermaid test window");
    let view = view_slot.borrow().clone().expect("mermaid view");

    // Insert a diagram block via typed Edit command.
    let block_id = view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(
                InsertMermaidDiagram::new("flowchart LR\nA-->B").with_caption("Initial"),
                cx,
            ),
            CommandOutcome::Executed
        );
        assert_eq!(view.document().blocks().len(), 2);
        view.document().blocks()[1].id()
    });

    draw_window(window, cx);

    // Toggle view mode is ReadOnly and must not mutate document or add undo history.
    let snapshot_before_toggle = JsonCodec
        .encode(view.read(cx).document())
        .expect("json before toggle")
        .into_string();
    let history_can_undo_before = view.read(cx).query(ToolbarState).can_undo;
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(ToggleMermaidViewMode { block_id }, cx),
            CommandOutcome::Executed
        );
        let status = view
            .query(gpui_rich::gpui::view::ExtensionRequest(
                &MermaidBlockStatusQuery { block_id },
            ))
            .expect("mermaid status query")
            .expect("status present");
        assert_eq!(status.mode, MermaidViewMode::Source);
    });
    assert_eq!(
        JsonCodec
            .encode(view.read(cx).document())
            .expect("json after toggle")
            .into_string(),
        snapshot_before_toggle
    );
    assert_eq!(
        view.read(cx).query(ToolbarState).can_undo,
        history_can_undo_before
    );

    draw_window(window, cx);

    // Split view mode is ReadOnly, renders cleanly side-by-side, and toggles back to Diagram.
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(
                SetMermaidViewMode {
                    block_id,
                    mode: MermaidViewMode::Split,
                },
                cx,
            ),
            CommandOutcome::Executed
        );
        let status = view
            .query(gpui_rich::gpui::view::ExtensionRequest(
                &MermaidBlockStatusQuery { block_id },
            ))
            .expect("mermaid status query in split mode")
            .expect("status present");
        assert_eq!(status.mode, MermaidViewMode::Split);
    });
    draw_window(window, cx);
    assert_eq!(
        JsonCodec
            .encode(view.read(cx).document())
            .expect("json after split mode")
            .into_string(),
        snapshot_before_toggle
    );
    assert_eq!(
        view.read(cx).query(ToolbarState).can_undo,
        history_can_undo_before
    );

    // Update source & caption, then verify Undo restores the previous source cleanly.
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(
                UpdateMermaidSource {
                    block_id,
                    source: "flowchart TD\nX-->Y".to_owned(),
                },
                cx,
            ),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.dispatch_extension_command(
                SetMermaidCaption {
                    block_id,
                    caption: Some("Updated".to_owned()),
                },
                cx,
            ),
            CommandOutcome::Executed
        );
        let updated = view
            .document()
            .find_block(block_id)
            .expect("updated block")
            .kind()
            .read_data::<MermaidSpec>()
            .expect("mermaid data");
        assert_eq!(updated.source, "flowchart TD\nX-->Y");
        assert_eq!(updated.caption.as_deref(), Some("Updated"));

        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        let restored = view
            .document()
            .find_block(block_id)
            .expect("restored block")
            .kind()
            .read_data::<MermaidSpec>()
            .expect("restored mermaid data");
        assert_eq!(restored.source, "flowchart LR\nA-->B");
        assert_eq!(restored.caption.as_deref(), Some("Initial"));
    });

    // Viewer policy blocks UpdateMermaidSource while permitting SetMermaidViewMode.
    view.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::viewer())),
            cx,
        );
        assert_eq!(
            view.dispatch_extension_command(
                UpdateMermaidSource {
                    block_id,
                    source: "flowchart TD\nBlocked".to_owned(),
                },
                cx,
            ),
            CommandOutcome::RejectedReadOnly
        );
        assert_eq!(
            view.dispatch_extension_command(
                SetMermaidViewMode {
                    block_id,
                    mode: MermaidViewMode::Diagram,
                },
                cx,
            ),
            CommandOutcome::Executed
        );
    });
}

fn verify_source_preserving_editing(cx: &mut App) {
    use gpui_rich::model::command::{MoveDirection, MoveUnit};
    use gpui_rich::model::source::SourceBuffer;

    let original = "# Heading  \r\nname = \"é\"\n";
    let view = cx.new(|cx| RichDocumentView::new_source(SourceBuffer::new(original.into()), cx));
    view.update(cx, |view, cx| {
        assert_eq!(view.source_buffer().unwrap().text(), original);
        view.select_source(2, 2, cx);
        let delete = RichCommand::Delete {
            direction: MoveDirection::Backward,
            unit: MoveUnit::Grapheme,
        };
        assert_eq!(view.dispatch_command(delete, cx), CommandOutcome::Executed);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "#Heading  \r\nname = \"é\"\n"
        );
        view.reveal_source(true, cx);
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_buffer().unwrap().text(), original);
        assert_eq!(view.source_syntax_revealed(), Some(true));

        let first_break = original.find('\r').unwrap();
        view.select_source(first_break, first_break + 2, cx);
        assert_eq!(
            view.query(gpui_rich::model::query::SelectedPlainText)
                .as_deref(),
            Some("\r\n")
        );
        assert_eq!(
            view.dispatch_command(RichCommand::PasteText("\r\nnew\r".into()), cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "# Heading  \r\nnew\rname = \"é\"\n"
        );
    });
}

fn verify_nested_source_mapping(cx: &mut App) {
    use gpui_rich::gpui::view::CaretBounds;
    use gpui_rich::model::command::{MoveDirection, MoveUnit};
    use gpui_rich::model::source::{
        SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
        SourceChangeSet, SourceLinePresentation, SourcePresentation, SourceRichPresentation,
        SourceTextMap,
    };

    struct NestedPresentation;

    impl SourcePresentation for NestedPresentation {
        fn project(
            &mut self,
            _: &SourceBuffer,
            _: Option<&SourceChangeSet>,
        ) -> Vec<SourceLinePresentation> {
            Vec::new()
        }

        fn project_rich(
            &mut self,
            source: &SourceBuffer,
            _: Option<&SourceChangeSet>,
        ) -> SourceRichPresentation {
            let [first, second, third] = source.lines() else {
                return SourceRichPresentation::default();
            };
            let mut maps = Vec::new();
            let mut leaf = |range: &std::ops::Range<usize>| {
                let text = &source.text()[range.clone()];
                maps.push(SourceTextMap {
                    source: range.clone(),
                    substitutions: Vec::new(),
                    hidden: if text.starts_with('@') {
                        std::iter::once(0..1).collect()
                    } else {
                        Vec::new()
                    },
                });
                BlockNode::new(
                    BlockId(0),
                    BlockKind::paragraph(InlineContent::plain(text)),
                    BlockStyle::default(),
                )
            };
            let first_leaf = leaf(first);
            let inner = BlockNode::new(
                BlockId(0),
                BlockKind::blockquote(vec![leaf(second), leaf(third)]),
                BlockStyle::default(),
            );
            SourceRichPresentation {
                blocks: vec![SourceBlockPresentation {
                    lines: 0..3,
                    block: BlockNode::new(
                        BlockId(0),
                        BlockKind::blockquote(vec![first_leaf, inner]),
                        BlockStyle::default(),
                    ),
                    interaction: SourceBlockInteraction::Interactive,
                    mapping: SourceBlockMapping::TextLeaves(maps),
                }],
                ..Default::default()
            }
        }
    }

    let original = "@alpha\r\n@beta\r\n@gamma";
    let second = original.find("@beta").unwrap();
    let third = original.find("@gamma").unwrap();
    let (window, view) = gpui_kit::open_window(fixed_window_options(720.0, 720.0), cx, |_, cx| {
        cx.new(|cx| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(original.into()), cx);
            view.set_source_presentation(Some(Box::new(NestedPresentation)), cx);
            view
        })
    })
    .expect("open nested source window");

    let caret = |offset, cx: &mut App| {
        view.update(cx, |view, cx| view.select_source(offset, offset, cx));
        draw_window(window, cx);
        assert_eq!(view.read(cx).source_selection(), Some(offset..offset));
        view.read(cx).query(CaretBounds).unwrap().origin
    };
    let second_origin = caret(second, cx);
    assert_eq!(caret(second + 1, cx), second_origin);
    assert!(caret(third + 1, cx).y > second_origin.y);

    view.update(cx, |view, cx| {
        view.select_source(second + 2, second + 2, cx);
        assert_eq!(
            view.dispatch_command(
                RichCommand::MoveCaret {
                    direction: MoveDirection::Forward,
                    unit: MoveUnit::Paragraph,
                    extend_selection: true,
                },
                cx,
            ),
            CommandOutcome::Executed,
        );
        assert_eq!(view.source_selection(), Some(second + 2..third));
        assert_eq!(
            view.dispatch_command(RichCommand::InsertText("Z".into()), cx),
            CommandOutcome::Executed,
        );
        assert_eq!(view.source_buffer().unwrap().text(), "@alpha\r\n@bZ@gamma");
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_selection(), Some(second + 2..third));
        view.reveal_source(true, cx);
        assert_eq!(view.source_selection(), Some(second + 2..third));
        view.reveal_source(false, cx);
        assert_eq!(view.source_selection(), Some(second + 2..third));
        assert_eq!(view.source_buffer().unwrap().text(), original);
    });
}

fn verify_markdown_paragraph_editing(cx: &mut App) {
    use gpui_rich::gpui::view::CaretBounds;
    use gpui_rich::model::command::{MoveDirection, MoveUnit};
    use gpui_rich::model::source::{MarkdownSourcePresentation, SourceBuffer};
    use gpui_rich::model::style::FontWeight;

    let original = "**first\r\n  second**  \r\nthird\\\nfourth\r\n\r\nnext";
    let (window, view) = gpui_kit::open_window(fixed_window_options(720.0, 720.0), cx, |_, cx| {
        cx.new(|cx| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(original.into()), cx);
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default().with_paragraph_mode(true),
                )),
                cx,
            );
            view
        })
    })
    .expect("open Markdown paragraph window");

    let first = original.find("first").unwrap();
    let second = original.find("second").unwrap();
    let third = original.find("third").unwrap();
    let fourth = original.find("fourth").unwrap();
    let caret_y = |offset, cx: &mut App| {
        view.update(cx, |view, cx| view.select_source(offset, offset, cx));
        draw_window(window, cx);
        assert_eq!(view.read(cx).source_selection(), Some(offset..offset));
        view.read(cx).query(CaretBounds).unwrap().origin.y
    };
    let first_y = caret_y(first, cx);
    assert_eq!(caret_y(second, cx), first_y);
    let third_y = caret_y(third, cx);
    assert!(third_y > first_y);
    assert!(caret_y(fourth, cx) > third_y);
    let blank = view.read(cx).document().blocks()[4].id();
    assert!(view.read(cx).query(BlockBounds(blank)).is_none());
    let document = view.read(cx).document();
    assert!(
        view.read(cx)
            .query(BlockBounds(document.blocks()[1].id()))
            .is_none()
    );
    let inline = document.blocks()[0].kind().inline_content().unwrap();
    assert!(inline.spans.iter().any(|span| {
        span.style.weight == Some(FontWeight::BOLD)
            && &inline.text[span.range.clone()] == "first second"
    }));

    view.update(cx, |view, cx| {
        let source_text = |view: &RichDocumentView| view.source_buffer().unwrap().text().to_owned();
        let undo = |view: &mut RichDocumentView, cx: &mut Context<RichDocumentView>| {
            assert_eq!(
                view.dispatch_command(RichCommand::Undo, cx),
                CommandOutcome::Executed
            );
            assert_eq!(source_text(view), original);
        };
        view.select_source(first, first, cx);
        assert_eq!(
            view.dispatch_command(
                RichCommand::MoveCaret {
                    direction: MoveDirection::Forward,
                    unit: MoveUnit::Paragraph,
                    extend_selection: false,
                },
                cx,
            ),
            CommandOutcome::Executed,
        );
        let separator = original.find("\r\n\r\n").unwrap() + 2;
        let next = separator + 2;
        assert_eq!(view.source_selection(), Some(next..next));

        let seam = original.find("\r\n  ").unwrap();
        for offset in [seam, second] {
            view.select_source(offset, offset, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::SplitBlock, cx),
                CommandOutcome::Executed
            );
            assert_eq!(
                source_text(view),
                original.replacen("\r\n  ", "\r\n\r\n  ", 1)
            );
            assert_eq!(
                view.source_selection().unwrap().start,
                if offset == seam { seam + 4 } else { second + 2 }
            );
            undo(view, cx);
        }

        view.select_source(next, next, cx);
        assert_eq!(
            view.dispatch_command(
                RichCommand::Delete {
                    direction: MoveDirection::Backward,
                    unit: MoveUnit::Grapheme,
                },
                cx
            ),
            CommandOutcome::Executed,
        );
        assert_eq!(source_text(view), original.replacen("\r\n\r\n", "", 1));
        undo(view, cx);

        view.select_source(second, second, cx);
        assert_eq!(
            view.dispatch_command(
                RichCommand::Delete {
                    direction: MoveDirection::Backward,
                    unit: MoveUnit::Grapheme,
                },
                cx
            ),
            CommandOutcome::Executed,
        );
        assert_eq!(source_text(view), original.replacen("\r\n  ", "", 1));
        undo(view, cx);
        assert_eq!(view.source_selection(), Some(second..second));

        let split = third + 2;
        for (command, inserted) in [
            (RichCommand::SplitBlock, "\n\n"),
            (RichCommand::InsertSoftBreak, "\n"),
        ] {
            view.select_source(split, split, cx);
            assert_eq!(view.dispatch_command(command, cx), CommandOutcome::Executed);
            assert_eq!(
                source_text(view),
                format!("{}{inserted}{}", &original[..split], &original[split..])
            );
            let caret = split + inserted.len();
            assert_eq!(view.source_selection(), Some(caret..caret));
            undo(view, cx);
        }

        view.select_source(second, second, cx);
        view.reveal_source(true, cx);
        assert_eq!(view.source_selection(), Some(second..second));
        assert_eq!(source_text(view), original);
        assert_eq!(
            view.dispatch_command(RichCommand::SplitBlock, cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            source_text(view),
            format!("{}\r\n{}", &original[..second], &original[second..])
        );
        undo(view, cx);
        view.reveal_source(false, cx);
        assert_eq!(view.source_selection(), Some(second..second));
        assert_eq!(source_text(view), original);
    });

    let spaced = "Alpha  \r\n    Beta\\\r\nGamma\r\nDelta\r\n\r\n\r\nEpsilon";
    view.update(cx, |view, cx| {
        view.set_source_buffer(SourceBuffer::new(spaced.into()), cx);
    });
    let alpha = caret_y(0, cx);
    let beta = caret_y(spaced.find("Beta").unwrap(), cx);
    let gamma = caret_y(spaced.find("Gamma").unwrap(), cx);
    assert!(alpha < beta && beta < gamma);
    assert_eq!(caret_y(spaced.find("Delta").unwrap(), cx), gamma);
    for line in [4, 5] {
        let blank = view.read(cx).document().blocks()[line].id();
        assert!(view.read(cx).query(BlockBounds(blank)).is_none());
    }
    view.update(cx, |view, cx| {
        view.set_source_presentation(
            Some(Box::new(
                MarkdownSourcePresentation::default()
                    .with_paragraph_mode(true)
                    .with_visible_soft_breaks(true),
            )),
            cx,
        );
    });
    let gamma = caret_y(spaced.find("Gamma").unwrap(), cx);
    assert!(caret_y(spaced.find("Delta").unwrap(), cx) > gamma);

    let boundary = "Alpha  \r\n\r\n\r\nBeta";
    view.update(cx, |view, cx| {
        view.set_source_buffer(SourceBuffer::new(boundary.into()), cx);
    });
    draw_window(window, cx);
    for line in [1, 2] {
        let blank = view.read(cx).document().blocks()[line].id();
        assert!(view.read(cx).query(BlockBounds(blank)).is_none());
    }
    assert_eq!(view.read(cx).source_buffer().unwrap().text(), boundary);

    for original in ["Alpha\r\nBeta", "Alpha  \r\nBeta", "Alpha\\\r\nBeta"] {
        let caret = original.find("Beta").unwrap();
        view.update(cx, |view, cx| {
            view.set_source_buffer(SourceBuffer::new(original.into()), cx);
            view.select_source(caret, caret, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::SplitBlock, cx),
                CommandOutcome::Executed
            );
            assert_eq!(view.source_buffer().unwrap().text(), "Alpha\r\n\r\nBeta");
            assert_eq!(view.source_selection(), Some(9..9));
        });
    }

    for visible in [false, true] {
        view.update(cx, |view, cx| {
            view.set_source_buffer(SourceBuffer::new("Alpha Beta".into()), cx);
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default()
                        .with_paragraph_mode(true)
                        .with_visible_soft_breaks(visible),
                )),
                cx,
            );
            view.select_source(6, 6, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::InsertSoftBreak, cx),
                CommandOutcome::Executed
            );
            assert_eq!(view.source_buffer().unwrap().text(), "Alpha \nBeta");
            assert_eq!(view.source_selection(), Some(7..7));
            assert_eq!(
                view.dispatch_command(RichCommand::InsertSoftBreak, cx),
                CommandOutcome::NoOp
            );
        });
        let alpha_y = caret_y(0, cx);
        let beta_y = caret_y(7, cx);
        assert_eq!(beta_y > alpha_y, visible);
    }

    for marker in ["  ", "   ", "\\", "\\\\"] {
        let hard = marker != "\\\\";
        let original = format!("Alpha{marker}Beta");
        let caret = "Alpha".len() + marker.len();
        view.update(cx, |view, cx| {
            view.set_source_buffer(SourceBuffer::new(original.clone()), cx);
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default().with_paragraph_mode(true),
                )),
                cx,
            );
            view.select_source(caret, caret, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::InsertSoftBreak, cx),
                CommandOutcome::Executed
            );
            assert_eq!(
                view.source_buffer().unwrap().text(),
                format!("Alpha{marker}\nBeta")
            );
        });
        let alpha_y = caret_y(0, cx);
        assert_eq!(caret_y(caret + 1, cx) > alpha_y, hard);
    }

    view.update(cx, |view, cx| {
        view.set_source_buffer(SourceBuffer::new("Alpha".into()), cx);
        view.select_source(5, 5, cx);
        assert_eq!(
            view.dispatch_command(RichCommand::SplitBlock, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_buffer().unwrap().text(), "Alpha\n\n");
    });
    draw_window(window, cx);
    let document = view.read(cx).document();
    assert!(
        view.read(cx)
            .query(BlockBounds(document.blocks()[1].id()))
            .is_none()
    );
    assert!(
        view.read(cx)
            .query(BlockBounds(document.blocks()[2].id()))
            .is_some()
    );
}

fn verify_markdown_source_projection(cx: &mut App) {
    use gpui_kit::ClipboardItem;
    use gpui_rich::gpui::view::{CaretBounds, TableGeometry};
    use gpui_rich::model::extensions::mermaid::MermaidSpec;
    use gpui_rich::model::source::{MarkdownSourcePresentation, SourceBuffer};
    use gpui_rich::model::style::FontWeight;

    let opened = "# Opened **title**\r\n\n```rust\r\nlet x = 1;\r\n```\n\n";
    let pasted =
        "| X | Y |\r\n| --- | --- |\n| α | β |\n\n```mermaid\nflowchart LR\nA --> B\n```\n";
    let (window, view) = gpui_kit::open_window(fixed_window_options(720.0, 720.0), cx, |_, cx| {
        cx.new(|cx| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(opened.into()), cx);
            view.set_source_presentation(Some(Box::new(MarkdownSourcePresentation::default())), cx);
            view.register_inline_renderer(StatusBadgeRenderer, cx)
                .expect("register renderer after Markdown presentation");
            view.select_source(0, 0, cx);
            view
        })
    })
    .expect("open source projection window");
    draw_window(window, cx);

    let projected_x = view
        .read(cx)
        .query(CaretBounds)
        .expect("projected caret")
        .origin
        .x;
    let heading = view.read(cx).document().blocks()[0].id();
    let code = view.read(cx).document().blocks()[2].id();
    let body = view.read(cx).document().blocks()[3].id();
    assert!(view.read(cx).query(BlockBounds(code)).is_some());
    assert!(view.read(cx).query(BlockBounds(body)).is_none());
    let code_content = view.read(cx).document().blocks()[2]
        .kind()
        .inline_content()
        .unwrap();
    assert_eq!(code_content.text, "let x = 1;");
    let title = view.read(cx).document().blocks()[0]
        .kind()
        .inline_content()
        .unwrap();
    assert!(title.spans.iter().any(|span| {
        span.style.weight == Some(FontWeight::BOLD) && &title.text[span.range.clone()] == "title"
    }));

    view.update(cx, |view, cx| {
        view.select_source(2, 2, cx);
    });
    draw_window(window, cx);
    assert_eq!(
        view.read(cx).query(CaretBounds).unwrap().origin.x,
        projected_x
    );
    view.update(cx, |view, cx| view.reveal_source(true, cx));
    draw_window(window, cx);
    assert!(view.read(cx).query(CaretBounds).unwrap().origin.x > projected_x);
    assert!(view.read(cx).query(BlockBounds(body)).is_some());

    view.update(cx, |view, cx| {
        view.select_source(opened.len(), opened.len(), cx);
        assert_eq!(
            view.paste_clipboard_item(&ClipboardItem::new_string(pasted.into()), false, cx),
            CommandOutcome::Executed
        );
        assert!(
            view.document()
                .blocks()
                .iter()
                .all(|block| block.kind().is_paragraph())
        );
        view.reveal_source(false, cx);
    });
    draw_window(window, cx);
    let table = view.read(cx).document().blocks()[6].id();
    let geometry = view
        .read(cx)
        .query(TableGeometry(table))
        .expect("rendered table");
    assert_eq!(geometry.row_spans.len(), 2);
    assert_eq!(geometry.column_spans.len(), 2);
    let mermaid = view.read(cx).document().blocks()[10]
        .read_data::<MermaidSpec>()
        .unwrap();
    assert_eq!(mermaid.source, "flowchart LR\nA --> B");
    assert_eq!(
        view.read(cx).source_buffer().unwrap().text(),
        format!("{opened}{pasted}")
    );

    window
        .update(cx, |_, window, cx| {
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: geometry.bounds.center(),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("click table preview");
    assert!(
        view.read(cx).document().blocks()[6]
            .kind()
            .is_builtin_table()
    );
    assert!(
        view.read(cx)
            .source_selection()
            .is_some_and(|range| range.start >= opened.len())
    );
    assert_eq!(view.read(cx).document().blocks()[0].id(), heading);
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_buffer().unwrap().text(), opened);

        let malformed = "|||||\r\n| --- | --- | --- |\r\n||||";
        view.set_source_buffer(SourceBuffer::new(String::new()), cx);
        view.select_source(0, 0, cx);
        assert_eq!(
            view.paste_clipboard_item(&ClipboardItem::new_string(malformed.into()), false, cx),
            CommandOutcome::Executed
        );
        let table = view.document().blocks()[0].kind().table_block().unwrap();
        assert_eq!(table.columns.len(), 4);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "|||||\r\n| --- | --- | --- | --- |\r\n|  |  |  |  |"
        );

        view.dispatch_command(RichCommand::Undo, cx);
        view.reveal_source(true, cx);
        view.paste_clipboard_item(&ClipboardItem::new_string(malformed.into()), false, cx);
        assert_eq!(view.source_buffer().unwrap().text(), malformed);
    });
}

fn verify_phase4_table_tab_smart_chip_and_policy_middleware(cx: &mut App) {
    struct Phase4Middleware {
        cancel_chips: Rc<RefCell<bool>>,
        observed: Rc<RefCell<Vec<(&'static str, bool)>>>,
    }

    impl CommandMiddleware for Phase4Middleware {
        fn before_command(
            &mut self,
            command: &ResolvedCommand<'_>,
            context: &MiddlewareContext<'_>,
        ) -> CommandDecision {
            self.observed
                .borrow_mut()
                .push((command.id(), context.policy().can_activate_smart_chips()));
            if matches!(command.command(), RichCommand::ActivateSmartChip { .. })
                && *self.cancel_chips.borrow()
            {
                return CommandDecision::Cancel;
            }
            CommandDecision::Continue
        }
    }

    let mut document = Document::new();
    let mut chip_inline = InlineContent::empty();
    let chip_object_id = chip_inline.push_object(
        InlineObject::SmartChip {
            kind: ChipKind::Person,
            label: "Ada".to_owned(),
            accent: None,
        },
        InlineStyle::default(),
    );
    let chip_block_id = document.add_paragraph(chip_inline, BlockStyle::default());
    let cell_0_para = document.alloc_block_id();
    let cell_1_para = document.alloc_block_id();
    let cell_0_id = document.alloc_block_id();
    let cell_1_id = document.alloc_block_id();
    let table_id = document.alloc_block_id();
    document.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Auto, ColumnSpec::Auto],
            column_kinds: Default::default(),
            rows: vec![TableRow {
                is_header: false,
                cells: vec![
                    TableCell::simple(
                        cell_0_id,
                        vec![BlockNode::new(
                            cell_0_para,
                            BlockKind::paragraph(InlineContent::plain("A")),
                            BlockStyle::default(),
                        )],
                    ),
                    TableCell::simple(
                        cell_1_id,
                        vec![BlockNode::new(
                            cell_1_para,
                            BlockKind::paragraph(InlineContent::plain("B")),
                            BlockStyle::default(),
                        )],
                    ),
                ],
            }],
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));
    for index in 0..30 {
        document.add_paragraph(
            InlineContent::plain(format!("Spacer line {index} for page scrolling.")),
            BlockStyle::default(),
        );
    }

    let cancel_chips = Rc::new(RefCell::new(false));
    let observed = Rc::new(RefCell::new(Vec::new()));
    let chip_events = Rc::new(RefCell::new(0usize));

    let view_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> = Rc::new(RefCell::new(None));
    let view_capture = Rc::clone(&view_slot);
    let cancel_for_build = Rc::clone(&cancel_chips);
    let observed_for_build = Rc::clone(&observed);
    let window = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(800.0), px(300.0)),
                ))),
                ..Default::default()
            },
            move |_window, cx| {
                let view = cx.new(|cx| {
                    let mut view = RichDocumentView::new(document, cx);
                    view.add_middleware(Phase4Middleware {
                        cancel_chips: cancel_for_build,
                        observed: observed_for_build,
                    });
                    view
                });
                *view_capture.borrow_mut() = Some(view.clone());
                view
            },
        )
        .expect("open phase 4 window");
    let view = view_slot.borrow().clone().expect("phase 4 view");
    let chip_events_sub = Rc::clone(&chip_events);
    cx.subscribe(&view, move |_view, event, _cx| {
        if matches!(event, RichDocumentEvent::SmartChipActivated { .. }) {
            *chip_events_sub.borrow_mut() += 1;
        }
    })
    .detach();

    draw_window(window.into(), cx);

    // 1. Read-only Tab navigation inside a table never mutates document or history.
    view.update(cx, |view, cx| {
        let pos = view.document().doc_pos_for_block(cell_0_para, 0).unwrap();
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                pos,
                Affinity::Downstream,
            )))),
            cx,
        );
    });
    window
        .update(cx, |view, window, cx| {
            window.focus(&view.focus_handle, cx);
            window.dispatch_action(Box::new(Indent), cx);
        })
        .expect("focus and tab in read-only table");
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.query(gpui_rich::model::query::SelectionState)
                .selection
                .and_then(|sel| match sel {
                    DocumentSelection::Text { focus, .. } => focus.leaf_block_id(),
                    DocumentSelection::TableCells { .. } => None,
                }),
            Some(cell_1_para)
        );
    });
    // Tab at the final cell in read-only mode must not insert a row or touch history.
    window
        .update(cx, |_view, window, cx| {
            window.dispatch_action(Box::new(Indent), cx);
        })
        .expect("tab at boundary in read-only table");
    view.read_with(cx, |view, _| {
        let rows = view
            .document()
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap()
            .rows
            .len();
        assert_eq!(rows, 1);
        assert!(!view.query(ToolbarState).can_undo);
    });

    // 2. Editable mode: NavigateTableCell at last cell is still non-mutating NoOp,
    //    while Tab action resolves to a distinct undoable InsertTableRow command.
    view.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::editable())),
            cx,
        );
        assert_eq!(
            view.dispatch_command(RichCommand::NavigateTableCell { forward: true }, cx),
            CommandOutcome::NoOp
        );
        assert!(!view.query(ToolbarState).can_undo);
    });
    observed.borrow_mut().clear();
    window
        .update(cx, |_view, window, cx| {
            window.dispatch_action(Box::new(Indent), cx);
        })
        .expect("tab at final cell in editable table");
    assert!(
        observed
            .borrow()
            .iter()
            .any(|(id, _)| *id == "rich.table.insert_row"),
        "editable Tab at last cell must dispatch InsertTableRow through middleware"
    );
    view.update(cx, |view, cx| {
        let rows = view
            .document()
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap()
            .rows
            .len();
        assert_eq!(rows, 2);
        assert!(view.query(ToolbarState).can_undo);
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        let rows_after_undo = view
            .document()
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap()
            .rows
            .len();
        assert_eq!(rows_after_undo, 1);
    });

    // 3. Static preview blocks smart-chip popovers and events; middleware can cancel activation.
    view.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new()
                .with_policy(ConfigChange::Set(InteractionPolicy::static_preview())),
            cx,
        );
        observed.borrow_mut().clear();
        assert_eq!(
            view.dispatch_command(
                RichCommand::ActivateSmartChip {
                    block_id: chip_block_id,
                    object_id: chip_object_id,
                },
                cx,
            ),
            CommandOutcome::RejectedByPolicy
        );
        assert_eq!(
            observed.borrow().last().copied(),
            Some(("rich.navigation.activate_smart_chip", false))
        );
        assert_eq!(*chip_events.borrow(), 0);

        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::viewer())),
            cx,
        );
        *cancel_chips.borrow_mut() = true;
        assert_eq!(
            view.dispatch_command(
                RichCommand::ActivateSmartChip {
                    block_id: chip_block_id,
                    object_id: chip_object_id,
                },
                cx,
            ),
            CommandOutcome::Cancelled
        );
        assert_eq!(*chip_events.borrow(), 0);

        *cancel_chips.borrow_mut() = false;
        assert_eq!(
            view.dispatch_command(
                RichCommand::ActivateSmartChip {
                    block_id: chip_block_id,
                    object_id: chip_object_id,
                },
                cx,
            ),
            CommandOutcome::Executed
        );
    });
    assert_eq!(*chip_events.borrow(), 1);

    // 4. PageDown / PageUp GPUI actions scroll by viewport height via RichCommand::ScrollBy.
    draw_window(window.into(), cx);
    window
        .update(cx, |_view, window, cx| {
            window.dispatch_action(Box::new(PageDown), cx);
        })
        .expect("page down");
    let scrolled_y = view
        .read(cx)
        .query(gpui_rich::gpui::view::ViewState)
        .scroll_y;
    assert!(
        scrolled_y > 0.0,
        "PageDown must scroll down by viewport height"
    );
    window
        .update(cx, |_view, window, cx| {
            window.dispatch_action(Box::new(PageUp), cx);
        })
        .expect("page up");
    assert!(
        view.read(cx)
            .query(gpui_rich::gpui::view::ViewState)
            .scroll_y
            < scrolled_y,
        "PageUp must scroll back up"
    );
}

fn verify_canvas_reorder_and_native_drop(cx: &mut App) {
    let mut document = Document::new();
    let first = document.add_paragraph(InlineContent::plain("One"), BlockStyle::default());
    let second = document.add_paragraph(InlineContent::plain("Two"), BlockStyle::default());
    let (handle, view) = gpui_kit::open_window(fixed_window_options(420.0, 260.0), cx, |_, cx| {
        cx.new(|cx| {
            RichDocumentView::new_with_config(
                document,
                gpui_rich::gpui::view::ViewConfig::default()
                    .with_policy(InteractionPolicy::editable())
                    .with_emit_hover_events(true),
                cx,
            )
        })
    })
    .expect("open canvas");
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    cx.subscribe(&view, move |_, event, _| {
        captured.borrow_mut().push(event.clone());
    })
    .detach();
    draw_window(handle, cx);
    let first_bounds = view
        .read(cx)
        .query(BlockBounds(first))
        .expect("first bounds");
    let second_bounds = view
        .read(cx)
        .query(BlockBounds(second))
        .expect("second bounds");
    let start = point(first_bounds.origin.x + px(5.0), first_bounds.center().y);
    let drop = point(
        second_bounds.origin.x + px(5.0),
        second_bounds.bottom() - px(1.0),
    );
    handle
        .update(cx, |_, window, cx| {
            for _ in 0..2 {
                window.dispatch_event(
                    MouseMoveEvent {
                        position: start,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            assert_eq!(
                view.read(cx).query(CurrentHoverTarget),
                Some(HoverTarget::Block(first))
            );
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Right,
                    position: start,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );

            assert!(view.update(cx, |view, cx| {
                view.start_canvas_drag(CanvasDragSource::Block(first), start, window, cx)
            }));
            window.dispatch_event(
                MouseMoveEvent {
                    position: drop,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position: drop,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("dispatch canvas input");
    let view_state = view.read(cx);
    assert_eq!(view_state.document().blocks()[0].id(), second);
    assert!(
        view_state
            .query(gpui_rich::model::query::SelectionState)
            .selection
            .is_none(),
        "reorder must not start text selection"
    );
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
    });
    draw_window(handle, cx);
    let first_bounds = view
        .read(cx)
        .query(BlockBounds(first))
        .expect("first bounds after undo");
    let file_position = point(first_bounds.origin.x + px(5.0), first_bounds.center().y);

    let path = std::path::PathBuf::from("/not-required-to-exist/gpui-rich-phase-5.txt");
    handle
        .update(cx, |_, window, cx| {
            window.dispatch_event(
                FileDropEvent::Entered {
                    position: file_position,
                    paths: ExternalPaths(std::iter::once(path.clone()).collect()),
                }
                .to_platform_input(),
                cx,
            );
            window.draw(cx).clear(cx);
            window.dispatch_event(
                FileDropEvent::Submit {
                    position: file_position,
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("dispatch platform file drop");
    view.update(cx, |view, cx| {
        view.dispatch_command(RichCommand::SetZoom(1.25), cx);
    });
    draw_window(handle, cx);
    draw_window(handle, cx);
    let events = events.borrow();
    assert_eq!(
        events
            .iter()
            .take_while(|event| !matches!(event, RichDocumentEvent::ContextMenuRequested { .. }))
            .filter(|event| {
                matches!(event, RichDocumentEvent::HoverChanged {
                    target: Some(HoverTarget::Block(id))
                } if *id == first)
            })
            .count(),
        1,
        "repeat moves must not emit a second event at the same target"
    );
    assert!(events.iter().any(|event| matches!(
        event,
        RichDocumentEvent::ContextMenuRequested { position, target: Some(_) } if *position == start
    )));
    assert!(
        events.iter().any(|event| matches!(
            event,
            RichDocumentEvent::FilesDropped { paths, pos }
                if paths == std::slice::from_ref(&path) && pos.leaf_block_id() == Some(first)
        )),
        "expected the native drop at the first block; observed {events:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event,
                RichDocumentEvent::ViewportChanged { zoom, .. } if *zoom == 1.25
            ))
            .count(),
        1
    );
    let view_state = view.read(cx);
    assert_eq!(view_state.document().blocks()[0].id(), first);
    assert!(
        !view_state.query(ToolbarState).can_undo,
        "file drop must not edit the document"
    );
}

fn verify_reversible_input_rules(cx: &mut App) {
    use gpui_rich::gpui::view::{InputRule, InputRuleContext, InputRuleFeature, InputRuleMatch};
    use gpui_rich::model::command::{MoveDirection, MoveUnit};

    struct ArrowRule;

    impl InputRule for ArrowRule {
        fn feature(&self) -> InputRuleFeature {
            InputRuleFeature::Text
        }

        fn plan(&self, context: &InputRuleContext<'_>) -> Option<InputRuleMatch> {
            if context.typed() != ">" || !context.prefix().ends_with('-') {
                return None;
            }
            let start = context.caret().offset - 1;
            let block_id = context.block().id();
            Some(
                Transaction::new(vec![
                    Step::DeleteRange {
                        block_id,
                        range: start..context.caret().offset,
                    },
                    Step::InsertText {
                        block_id,
                        offset: start,
                        text: "→".into(),
                        style: None,
                    },
                ])
                .with_selections(None, Some(context.caret_at(start + "→".len())))
                .into(),
            )
        }
    }

    let backspace = RichCommand::Delete {
        direction: MoveDirection::Backward,
        unit: MoveUnit::Grapheme,
    };
    for (prefix, typed, converted, literal, bold) in [
        ("**é*", "*", "é", "**é**", true),
        ("é-", ">", "é→", "é->", false),
    ] {
        let mut document = Document::new();
        let id = document.add_paragraph(InlineContent::plain(prefix), BlockStyle::default());
        let position = document.doc_pos_for_block(id, prefix.len()).unwrap();
        let mut policy = InteractionPolicy::editable();
        policy.editing.input_rules = true;
        policy.editing.formatting.lists = false;
        let view = cx.new(|cx| {
            let mut view = RichDocumentView::new_with_config(
                document,
                gpui_rich::gpui::view::ViewConfig::default().with_policy(policy),
                cx,
            );
            view.dispatch_command(
                RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                    position,
                    Affinity::Downstream,
                )))),
                cx,
            );
            view.register_markdown_input_rules();
            view.register_input_rule(ArrowRule);
            view
        });
        view.update(cx, |view, cx| {
            let inline = |document: &Document| {
                document
                    .find_block(id)
                    .unwrap()
                    .kind()
                    .inline_content()
                    .unwrap()
                    .clone()
            };
            assert_eq!(
                view.dispatch_command(RichCommand::InsertText(typed.into()), cx),
                CommandOutcome::Executed
            );
            let formatted = inline(view.document());
            assert_eq!(formatted.text, converted);
            if bold {
                assert_eq!(
                    formatted.style_at_caret("é".len()).weight,
                    Some(gpui_rich::model::style::FontWeight::BOLD)
                );
            }
            assert_eq!(
                view.dispatch_command(backspace.clone(), cx),
                CommandOutcome::Executed
            );
            let restored = inline(view.document());
            assert_eq!(restored.text, literal);
            assert_eq!(restored.style_at_caret(literal.len()).weight, None);
            assert_eq!(
                view.query(gpui_rich::model::query::SelectionState)
                    .selection,
                view.document()
                    .doc_pos_for_block(id, literal.len())
                    .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream))
            );
            assert_eq!(
                view.dispatch_command(backspace.clone(), cx),
                CommandOutcome::Executed
            );
            assert_eq!(inline(view.document()).text, prefix);
        });
    }
}

fn verify_range_commits_are_atomic(cx: &mut App) {
    use gpui_rich::gpui::completion::{
        CompletionAccept, CompletionItem, CompletionProvider, CompletionQueryContext,
        CompletionQueryResult, CompletionTrigger,
    };
    use gpui_rich::gpui::view::{Enter, ToolbarState, ViewConfig, ViewState};
    use gpui_rich::model::query::SelectionState;
    use std::cell::Cell;

    struct HeadingCompletion([CompletionTrigger; 1]);
    impl CompletionProvider for HeadingCompletion {
        fn id(&self) -> &'static str {
            "acme.test.heading"
        }

        fn triggers(&self) -> &[CompletionTrigger] {
            &self.0
        }

        fn query(
            &self,
            _: &CompletionQueryContext<'_>,
            _: gpui_kit::WeakEntity<RichDocumentView>,
            _: &mut App,
        ) -> CompletionQueryResult {
            CompletionQueryResult::Ready(vec![CompletionItem::new(
                "heading",
                "Heading",
                CompletionAccept::command(RichCommand::SetHeading(Some(1))),
            )])
        }
    }

    struct CancelRangeCommit(Rc<Cell<bool>>);
    impl CommandMiddleware for CancelRangeCommit {
        fn before_command(
            &mut self,
            command: &ResolvedCommand<'_>,
            _: &MiddlewareContext<'_>,
        ) -> CommandDecision {
            if self.0.get()
                && matches!(
                    command.command(),
                    RichCommand::SetHeading(_) | RichCommand::ReplaceText { .. }
                )
            {
                CommandDecision::Cancel
            } else {
                CommandDecision::Continue
            }
        }
    }

    let mut document = Document::new();
    let block = document.add_paragraph(InlineContent::plain("/head rest"), BlockStyle::default());
    let cancel = Rc::new(Cell::new(true));
    let cancel_for_middleware = cancel.clone();
    let (handle, view) =
        gpui_kit::open_window(fixed_window_options(420.0, 260.0), cx, move |_, cx| {
            cx.new(|cx| {
                let mut view = RichDocumentView::new_with_config(
                    document,
                    ViewConfig::default().with_policy(InteractionPolicy::editable()),
                    cx,
                );
                view.add_middleware(CancelRangeCommit(cancel_for_middleware));
                view.register_completion_provider(HeadingCompletion([CompletionTrigger::prefix(
                    "/",
                )]))
                .expect("register heading completion");
                view
            })
        })
        .expect("open completion view");
    let selection = DocumentSelection::caret(DocPos::top_level(block, 5), Affinity::Downstream);
    view.update(cx, |view, cx| {
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(selection.clone()))),
            cx,
        );
    });
    let revision = view.read(cx).query(ViewState).document_revision;
    let accept = |cx: &mut App| {
        handle
            .update(cx, |_, window, cx| {
                let focus = view.read(cx).focus_handle.clone();
                window.focus(&focus, cx);
                view.update(cx, |view, cx| assert!(view.trigger_completion(cx)));
                window.draw(cx).clear(cx);
                focus.dispatch_action(&Enter, window, cx);
            })
            .expect("accept heading completion");
    };
    let inline = |view: &RichDocumentView| {
        view.document()
            .find_block(block)
            .and_then(|block| block.kind().inline_content())
            .expect("text block")
            .text
            .clone()
    };

    accept(cx);
    assert_eq!(inline(view.read(cx)), "/head rest");
    assert_eq!(
        view.read(cx).query(SelectionState).selection,
        Some(selection.clone())
    );
    assert_eq!(view.read(cx).query(ViewState).document_revision, revision);
    assert!(!view.read(cx).query(ToolbarState).can_undo);

    cancel.set(false);
    accept(cx);
    assert_eq!(inline(view.read(cx)), " rest");
    assert_eq!(
        view.read(cx)
            .document()
            .find_block(block)
            .and_then(|block| block.kind().heading_data())
            .map(|heading| heading.level),
        Some(1),
    );
    assert_eq!(
        view.read(cx).query(ViewState).document_revision,
        revision + 1
    );
    assert_eq!(view.read(cx).query(ToolbarState).undo_len, 1);
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.query(SelectionState).selection,
            Some(selection.clone())
        );
    });
    assert_eq!(inline(view.read(cx)), "/head rest");

    cancel.set(true);
    let replace_from_ime = |cx: &mut App| {
        handle
            .update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    gpui_kit::EntityInputHandler::replace_text_in_range(
                        view,
                        Some(5..10),
                        " ending",
                        window,
                        cx,
                    );
                });
            })
            .expect("replace text through IME");
    };
    replace_from_ime(cx);
    assert_eq!(inline(view.read(cx)), "/head rest");
    assert_eq!(
        view.read(cx).query(SelectionState).selection,
        Some(selection)
    );
    assert!(!view.read(cx).query(ToolbarState).can_undo);
    cancel.set(false);
    replace_from_ime(cx);
    assert_eq!(inline(view.read(cx)), "/head ending");
    assert_eq!(view.read(cx).query(ToolbarState).undo_len, 1);
}

fn verify_markdown_code_fence_completion(cx: &mut App) {
    use gpui_rich::model::source::{MarkdownSourcePresentation, SourceBuffer};

    let editor = cx.new(|cx| {
        let mut view = RichDocumentView::new_source(SourceBuffer::new("``".into()), cx);
        view.set_source_presentation(Some(Box::new(MarkdownSourcePresentation::default())), cx);
        view
    });
    editor.update(cx, |view, cx| {
        view.select_source(2, 2, cx);
        view.dispatch_command(RichCommand::InsertText("`".into()), cx);
        assert_eq!(view.source_buffer().unwrap().text(), "```");
        assert_eq!(view.source_selection(), Some(3..3));
        assert_eq!(
            view.dispatch_command(RichCommand::SplitBlock, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_buffer().unwrap().text(), "```\n\n```");
        assert_eq!(view.source_selection(), Some(4..4));
        view.dispatch_command(RichCommand::Undo, cx);
        assert_eq!(view.source_buffer().unwrap().text(), "```");
        assert_eq!(view.source_selection(), Some(3..3));
        view.dispatch_command(RichCommand::Redo, cx);
        view.dispatch_command(RichCommand::InsertText("code".into()), cx);
        assert_eq!(view.source_buffer().unwrap().text(), "```\ncode\n```");

        let opening = "Intro\r\n\r\n  ~~~~rust";
        view.set_source_buffer(SourceBuffer::new(opening.into()), cx);
        view.select_source(opening.len(), opening.len(), cx);
        view.dispatch_command(RichCommand::SplitBlock, cx);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "Intro\r\n\r\n  ~~~~rust\r\n\r\n  ~~~~"
        );
        let body_start = opening.len() + 2;
        assert_eq!(view.source_selection(), Some(body_start..body_start));
        view.dispatch_command(RichCommand::SplitBlock, cx);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "Intro\r\n\r\n  ~~~~rust\r\n\r\n\r\n  ~~~~"
        );

        view.set_source_buffer(SourceBuffer::new("```".into()), cx);
        view.reveal_source(true, cx);
        view.select_source(3, 3, cx);
        view.dispatch_command(RichCommand::SplitBlock, cx);
        assert_eq!(view.source_buffer().unwrap().text(), "```\n");
    });
}

fn verify_markdown_typing_and_checklist_scroll(cx: &mut App) {
    use gpui_rich::gpui::view::ViewState;
    use gpui_rich::model::block::block_kinds;
    use gpui_rich::model::source::{MarkdownSourcePresentation, SourceBuffer};
    use gpui_rich::model::style::StyleId;

    let (window, editor) =
        gpui_kit::open_window(fixed_window_options(600.0, 360.0), cx, |_, cx| {
            cx.new(|cx| {
                let mut view = RichDocumentView::new_source(SourceBuffer::new(String::new()), cx);
                view.set_source_presentation(
                    Some(Box::new(
                        MarkdownSourcePresentation::default().with_paragraph_mode(true),
                    )),
                    cx,
                );
                view
            })
        })
        .expect("open Markdown editor");
    editor.update(cx, |view, cx| {
        let kind = |view: &RichDocumentView| {
            view.document().blocks()[0]
                .kind()
                .semantic_kind()
                .to_owned()
        };
        for (marker, expected) in [
            (">", block_kinds::BLOCKQUOTE),
            ("-", block_kinds::LIST_ITEM),
            ("1.", block_kinds::LIST_ITEM),
        ] {
            view.set_source_buffer(SourceBuffer::new(marker.into()), cx);
            view.select_source(marker.len(), marker.len(), cx);
            assert_eq!(kind(view), block_kinds::PARAGRAPH);
            assert_eq!(
                view.dispatch_command(RichCommand::InsertText(" ".into()), cx),
                CommandOutcome::Executed
            );
            assert_eq!(kind(view), expected);
        }
        view.set_source_buffer(SourceBuffer::new("##".into()), cx);
        view.select_source(2, 2, cx);
        assert_eq!(
            view.document().blocks()[0].style().named_style,
            Some(StyleId::NORMAL)
        );
        view.dispatch_command(RichCommand::InsertText(" ".into()), cx);
        assert_eq!(
            view.document().blocks()[0].style().named_style,
            Some(StyleId::heading(2))
        );

        let quoted = "> alpha\r\n> beta\r\n> > nested";
        view.set_source_buffer(SourceBuffer::new(quoted.into()), cx);
        let offset = quoted.find("beta").unwrap() + 2;
        view.select_source(offset, offset, cx);
        assert_eq!(kind(view), block_kinds::BLOCKQUOTE);
        assert_eq!(view.source_selection(), Some(offset..offset));
        view.dispatch_command(RichCommand::InsertText("!".into()), cx);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "> alpha\r\n> be!ta\r\n> > nested"
        );
        assert_eq!(kind(view), block_kinds::BLOCKQUOTE);
        view.dispatch_command(RichCommand::SplitBlock, cx);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "> alpha\r\n> be!\r\n> \r\n> ta\r\n> > nested"
        );
        assert_eq!(kind(view), block_kinds::BLOCKQUOTE);
    });

    let text = format!(
        "{}- [ ] task\n\n{}",
        "Paragraph\n\n".repeat(24),
        "More\n\n".repeat(24)
    );
    let task_offset = text.find("- [ ]").unwrap();
    let task_id = editor.update(cx, |view, cx| {
        view.set_source_buffer(SourceBuffer::new(text.clone()), cx);
        view.select_source(0, 0, cx);
        let line = view
            .source_buffer()
            .unwrap()
            .line_position(task_offset)
            .unwrap()
            .0;
        view.document().blocks()[line].id()
    });
    draw_window(window, cx);
    editor.update(cx, |view, cx| {
        view.dispatch_command(
            RichCommand::ScrollBy {
                delta_x: 0.0,
                delta_y: -800.0,
            },
            cx,
        );
    });
    draw_window(window, cx);
    let before = editor.read(cx).query(ViewState).scroll_y;
    assert!(before > 300.0);
    editor.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::ToggleChecklistItem(task_id), cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_selection(), Some(0..0));
        assert_eq!(
            view.source_buffer().unwrap().text(),
            text.replace("[ ]", "[x]")
        );
    });
    draw_window(window, cx);
    assert!((editor.read(cx).query(ViewState).scroll_y - before).abs() < 1.0);
}

#[test]
fn gpui_extension_type_safety_end_to_end() {
    let app = gpui_kit::platform::headless();

    let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let failure_for_run = Arc::clone(&failure);

    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        register_default_keybindings(cx);

        let sync_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            verify_two_views_badge_policy_middleware_and_clipboard(cx);
            verify_payload_cache_unknown_fields_and_diagnostics(cx);
            verify_large_table_decoration_culling(cx);
            verify_mermaid_extension_commands_and_policy(cx);
            verify_source_preserving_editing(cx);
            verify_markdown_source_projection(cx);
            verify_markdown_code_fence_completion(cx);
            verify_markdown_paragraph_editing(cx);
            verify_markdown_typing_and_checklist_scroll(cx);
            verify_nested_source_mapping(cx);
            verify_phase4_table_tab_smart_chip_and_policy_middleware(cx);
            verify_canvas_reorder_and_native_drop(cx);
            verify_reversible_input_rules(cx);
            verify_range_commits_are_atomic(cx);
        }));
        if let Err(payload) = sync_result {
            let message = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_else(|| "panic in synchronous GPUI test".to_owned());
            if let Ok(mut slot) = failure_for_run.lock() {
                *slot = Some(message);
            }
            cx.spawn(async move |cx| {
                cx.update(|cx| cx.quit());
            })
            .detach();
            return;
        }

        let missing_id = ImageAssetId::new("missing.png").unwrap();
        let broken_id = ImageAssetId::new("asset://test/broken.png").unwrap();
        let bundled_id = ImageAssetId::new(concat!(
            "DATA:image/png;BASE64,",
            "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGO4ppLC0fAEAAlLAsu5bKHnAAAAAElFTkSuQmCC"
        ))
        .unwrap();
        let invalid_bundle = ImageAssetId::new("data:image/png;base64,not!base64").unwrap();
        let provider = MemoryAssetProvider::new();
        provider.insert_encoded(
            broken_id.clone(),
            gpui_kit::ImageFormat::Png,
            b"not a valid png payload".to_vec(),
        );

        let mut image_doc = Document::new();
        let mut inline = InlineContent::empty();
        for asset_id in [&missing_id, &broken_id, &bundled_id, &invalid_bundle] {
            inline.push_object(
                InlineObject::Image {
                    asset_id: asset_id.clone(),
                    width_pt: 40.0,
                    height_pt: 40.0,
                    alt: "image".to_owned(),
                    valign: InlineVAlign::Baseline,
                },
                InlineStyle::default(),
            );
        }
        image_doc.add_paragraph(inline, BlockStyle::default());
        let initial_snapshot = JsonCodec
            .encode(&image_doc)
            .expect("initial json")
            .into_string();

        let image_view_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> =
            Rc::new(RefCell::new(None));
        let image_view_capture = Rc::clone(&image_view_slot);
        let image_window = cx
            .open_window(fixed_window_options(640.0, 240.0), move |_window, cx| {
                let view = cx.new(|cx| RichDocumentView::new(image_doc, cx));
                *image_view_capture.borrow_mut() = Some(view.clone());
                view
            })
            .expect("open image window");
        let image_view = image_view_slot.borrow().clone().expect("image view");
        draw_window(image_window.into(), cx);

        let failure_for_async = Arc::clone(&failure_for_run);
        cx.spawn(async move |cx| {
            for _ in 0..40 {
                let ready = cx.update(|cx| {
                    let view = image_view.read(cx);
                    matches!(view.asset_state(&bundled_id), Some(LoadedAsset::Ready(_)))
                });
                if ready {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let ready_without_provider = cx.update(|cx| {
                let view = image_view.read(cx);
                let ready = matches!(view.asset_state(&bundled_id), Some(LoadedAsset::Ready(_)))
                    && view.asset_state(&missing_id).is_none();
                image_view.update(cx, |view, cx| {
                    view.set_asset_provider(Some(Arc::new(provider)), cx);
                });
                draw_window(image_window.into(), cx);
                ready
            });

            // Wait up to 2 seconds for background decode tasks to settle.
            for _ in 0..40 {
                let settled = cx.update(|cx| {
                    let view = image_view.read(cx);
                    matches!(view.asset_state(&missing_id), Some(LoadedAsset::Failed(_)))
                        && matches!(view.asset_state(&broken_id), Some(LoadedAsset::Failed(_)))
                        && matches!(view.asset_state(&bundled_id), Some(LoadedAsset::Ready(_)))
                        && matches!(view.asset_state(&invalid_bundle), Some(LoadedAsset::Failed(_)))
                });
                if settled {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }

            let async_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                assert!(ready_without_provider, "bundled image must load without a provider");
                cx.update(|cx| {
                    let view = image_view.read(cx);
                    match view.asset_state(&missing_id) {
                        Some(LoadedAsset::Failed(ImageAssetError::NotFound {
                            asset_id, ..
                        })) => {
                            assert_eq!(asset_id, &missing_id);
                        }
                        other => {
                            panic!("expected NotFound failure for missing asset, got {other:?}")
                        }
                    }
                    match view.asset_state(&broken_id) {
                        Some(LoadedAsset::Failed(
                            error @ ImageAssetError::Decode { asset_id, .. },
                        )) => {
                            assert_eq!(asset_id, &broken_id);
                            assert!(error.source().is_some(), "decode failure must retain cause");
                        }
                        other => {
                            panic!("expected Decode failure for broken asset, got {other:?}")
                        }
                    }
                    assert!(
                        matches!(view.asset_state(&bundled_id), Some(LoadedAsset::Ready(_))),
                        "bundled image must not be requested from the host provider"
                    );
                    assert!(matches!(
                        view.asset_state(&invalid_bundle),
                        Some(LoadedAsset::Failed(error @ ImageAssetError::Decode { .. }))
                            if error.source().is_some()
                    ));
                    assert!(
                        !view.query(ToolbarState).can_undo,
                        "asset loading must not add history"
                    );
                    let after_snapshot = JsonCodec
                        .encode(view.document())
                        .expect("after json")
                        .into_string();
                    assert_eq!(
                        after_snapshot, initial_snapshot,
                        "asset loading must not mutate document"
                    );
                });
            }));

            if let Err(payload) = async_result {
                let message = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_else(|| "panic in async GPUI test".to_owned());
                if let Ok(mut slot) = failure_for_async.lock() {
                    *slot = Some(message);
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    if let Some(message) = failure.lock().expect("failure lock").take() {
        panic!("GPUI integration test failed: {message}");
    }
}
