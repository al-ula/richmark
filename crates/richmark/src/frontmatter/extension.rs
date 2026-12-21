//! Interactive `gpui-rich` extension plugin, runtime state, and commands for frontmatter cards.

use super::editor::FrontmatterSourceEditor;
use super::parse::{FrontmatterEntry, FrontmatterParseError, parse_frontmatter_body};
use super::render::FrontmatterBlockRenderer;
use super::{FrontmatterCardView, FrontmatterFormat, FrontmatterSpec};
use gpui_kit::{Context, Entity, Task, WeakEntity};
use gpui_rich::gpui::extension::{ExtensionPlugin, ExtensionRegistrationError, ReadCommandOutcome};
use gpui_rich::gpui::view::RichDocumentView;
use gpui_rich::model::block::BlockId;
use gpui_rich::model::command::{Edit, ExtensionCommand, ReadOnly};
use gpui_rich::model::transaction::{HistoryMergeGroup, Step, Transaction};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

const MAX_PARSE_CACHE_ENTRIES: usize = 32;

pub(super) type CachedParseResult = Arc<Result<Vec<FrontmatterEntry>, FrontmatterParseError>>;

/// Read-only [`ExtensionCommand`] that updates collapse or view state for a single frontmatter card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetFrontmatterCardState {
    pub block_id: BlockId,
    pub collapsed: Option<bool>,
    pub view: Option<FrontmatterCardView>,
}

impl ExtensionCommand for SetFrontmatterCardState {
    const ID: &'static str = "richmark.frontmatter.set_card_state";
    type Effect = ReadOnly;
}

/// Read-only [`ExtensionCommand`] that updates default collapse and view preferences for all
/// frontmatter cards in a [`RichDocumentView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetFrontmatterCardDefaults {
    pub default_collapsed: bool,
    pub default_view: FrontmatterCardView,
    pub reset_overrides: bool,
}

impl ExtensionCommand for SetFrontmatterCardDefaults {
    const ID: &'static str = "richmark.frontmatter.set_card_defaults";
    type Effect = ReadOnly;
}

/// Edit [`ExtensionCommand`] that updates the raw body text of a [`FrontmatterSpec`] block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateFrontmatterSource {
    pub block_id: BlockId,
    pub source: String,
}

impl ExtensionCommand for UpdateFrontmatterSource {
    const ID: &'static str = "richmark.frontmatter.update_source";
    type Effect = Edit;
}

pub(super) struct FrontmatterRuntimeState {
    pub(super) parent_view: WeakEntity<RichDocumentView>,
    pub(super) default_collapsed: bool,
    pub(super) default_view: FrontmatterCardView,
    pub(super) block_collapsed: HashMap<BlockId, bool>,
    pub(super) block_views: HashMap<BlockId, FrontmatterCardView>,
    pub(super) editors: HashMap<BlockId, Entity<FrontmatterSourceEditor>>,
    pub(super) copied_block: Option<BlockId>,
    pub(super) copy_reset_task: Option<Task<()>>,
    parse_cache: HashMap<(FrontmatterFormat, u64), CachedParseResult>,
}

impl FrontmatterRuntimeState {
    fn new(
        parent_view: WeakEntity<RichDocumentView>,
        default_collapsed: bool,
        default_view: FrontmatterCardView,
    ) -> Self {
        Self {
            parent_view,
            default_collapsed,
            default_view,
            block_collapsed: HashMap::new(),
            block_views: HashMap::new(),
            editors: HashMap::new(),
            copied_block: None,
            copy_reset_task: None,
            parse_cache: HashMap::new(),
        }
    }

    pub(super) fn is_collapsed(&self, block_id: BlockId) -> bool {
        self.block_collapsed
            .get(&block_id)
            .copied()
            .unwrap_or(self.default_collapsed)
    }

    pub(super) fn card_view(&self, block_id: BlockId) -> FrontmatterCardView {
        self.block_views
            .get(&block_id)
            .copied()
            .unwrap_or(self.default_view)
    }

    pub(super) fn parsed(&mut self, format: FrontmatterFormat, source: &str) -> CachedParseResult {
        let key = (format, hash_source(source));
        if let Some(existing) = self.parse_cache.get(&key) {
            return Arc::clone(existing);
        }
        if self.parse_cache.len() >= MAX_PARSE_CACHE_ENTRIES {
            self.parse_cache.clear();
        }
        let parsed = Arc::new(parse_frontmatter_body(format, source));
        self.parse_cache.insert(key, Arc::clone(&parsed));
        parsed
    }
}

fn hash_source(source: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

/// [`ExtensionPlugin`] installing Richmark's collapsible frontmatter properties card renderer
/// and interactive source-editing commands.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrontmatterExtension {
    default_collapsed: bool,
    default_view: FrontmatterCardView,
}

impl FrontmatterExtension {
    /// Creates a [`FrontmatterExtension`] with default expanded `Fields` presentation.
    pub const fn new() -> Self {
        Self {
            default_collapsed: false,
            default_view: FrontmatterCardView::Fields,
        }
    }

    /// Configures whether frontmatter cards start collapsed by default.
    pub const fn with_default_collapsed(mut self, collapsed: bool) -> Self {
        self.default_collapsed = collapsed;
        self
    }

    /// Configures whether expanded frontmatter cards default to `Fields` or `Source`.
    pub const fn with_default_view(mut self, view: FrontmatterCardView) -> Self {
        self.default_view = view;
        self
    }
}

impl ExtensionPlugin for FrontmatterExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        view_context: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        let state = Rc::new(RefCell::new(FrontmatterRuntimeState::new(
            view_context.weak_entity(),
            self.default_collapsed,
            self.default_view,
        )));

        view.register_block_renderer(
            FrontmatterBlockRenderer::new(Rc::clone(&state)),
            view_context,
        )?;

        let card_state = Rc::clone(&state);
        view.register_read_command::<SetFrontmatterCardState>(move |command, context| {
            let Some(block) = context.document().find_block(command.block_id) else {
                return ReadCommandOutcome::NoOp;
            };
            if block.read_data::<FrontmatterSpec>().is_err() {
                return ReadCommandOutcome::NoOp;
            }
            let mut runtime = card_state.borrow_mut();
            let mut changed = false;
            if let Some(collapsed) = command.collapsed
                && runtime.is_collapsed(command.block_id) != collapsed
            {
                runtime.block_collapsed.insert(command.block_id, collapsed);
                if collapsed {
                    runtime.editors.remove(&command.block_id);
                }
                changed = true;
            }
            if let Some(next_view) = command.view
                && runtime.card_view(command.block_id) != next_view
            {
                runtime.block_views.insert(command.block_id, next_view);
                if next_view == FrontmatterCardView::Fields {
                    runtime.editors.remove(&command.block_id);
                }
                changed = true;
            }
            if !changed {
                return ReadCommandOutcome::NoOp;
            }
            context.invalidate_block_layout(command.block_id);
            ReadCommandOutcome::Executed
        })?;

        let defaults_state = Rc::clone(&state);
        view.register_read_command::<SetFrontmatterCardDefaults>(move |command, context| {
            let mut runtime = defaults_state.borrow_mut();
            let changed = runtime.default_collapsed != command.default_collapsed
                || runtime.default_view != command.default_view
                || (command.reset_overrides
                    && (!runtime.block_collapsed.is_empty() || !runtime.block_views.is_empty()));
            if !changed {
                return ReadCommandOutcome::NoOp;
            }
            runtime.default_collapsed = command.default_collapsed;
            runtime.default_view = command.default_view;
            if command.reset_overrides {
                runtime.block_collapsed.clear();
                runtime.block_views.clear();
            }
            if command.default_collapsed || command.default_view == FrontmatterCardView::Fields {
                runtime.editors.clear();
            }
            let block_ids: Vec<BlockId> = context
                .document()
                .blocks()
                .iter()
                .filter(|block| block.read_data::<FrontmatterSpec>().is_ok())
                .map(|block| block.id())
                .collect();
            for block_id in block_ids {
                context.invalidate_block_layout(block_id);
            }
            ReadCommandOutcome::Executed
        })?;

        view.register_edit_command::<UpdateFrontmatterSource>(|command, context| {
            let block = context.document().find_block(command.block_id)?;
            let mut data = block.read_data::<FrontmatterSpec>().ok()?.into_owned();
            if data.source == command.source {
                return None;
            }
            data.source = command.source.clone();
            context.set_history_group(HistoryMergeGroup::Typing {
                block_id: command.block_id,
            });
            Some(Transaction::new(vec![Step::update_block_data::<
                FrontmatterSpec,
            >(command.block_id, data)]))
        })?;

        Ok(())
    }
}
