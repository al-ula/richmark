use super::*;

pub(super) fn remove_path_segment_from_selection(
    selection: DocumentSelection,
    removed_id: BlockId,
) -> DocumentSelection {
    match selection {
        DocumentSelection::Text {
            anchor,
            focus,
            affinity,
            goal_x,
            stored_marks,
        } => DocumentSelection::Text {
            anchor: remove_path_segment_from_pos(anchor, removed_id),
            focus: remove_path_segment_from_pos(focus, removed_id),
            affinity,
            goal_x,
            stored_marks,
        },
        other => other,
    }
}

fn insert_path_ancestor_in_pos(
    mut pos: DocPos,
    wrapped_ids: &[BlockId],
    ancestor_id: BlockId,
) -> DocPos {
    if let Some(insert_at) = pos.path.iter().position(|segment| match *segment {
        PathSegment::Block(id) | PathSegment::TableCell { table_id: id, .. } => {
            wrapped_ids.contains(&id)
        }
    }) {
        pos.path.insert(insert_at, PathSegment::Block(ancestor_id));
    }
    pos
}

pub(super) fn insert_path_ancestor_in_selection(
    selection: DocumentSelection,
    wrapped_ids: &[BlockId],
    ancestor_id: BlockId,
) -> DocumentSelection {
    match selection {
        DocumentSelection::Text {
            anchor,
            focus,
            affinity,
            goal_x,
            stored_marks,
        } => DocumentSelection::Text {
            anchor: insert_path_ancestor_in_pos(anchor, wrapped_ids, ancestor_id),
            focus: insert_path_ancestor_in_pos(focus, wrapped_ids, ancestor_id),
            affinity,
            goal_x,
            stored_marks,
        },
        other => other,
    }
}

pub(super) fn bump_blocks_using_named_style(
    blocks: &mut [BlockNode],
    style_id: StyleId,
    affected: &mut Vec<BlockId>,
) {
    for block in blocks {
        if block.style.named_style == Some(style_id) {
            block.bump_version();
            affected.push(block.id);
        }
        match &mut block.kind {
            BlockKind::Container { children, .. } => {
                bump_blocks_using_named_style(children, style_id, affected);
            }
            BlockKind::Grid { table, .. } => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        bump_blocks_using_named_style(&mut cell.blocks, style_id, affected);
                    }
                }
            }
            BlockKind::Text { .. } | BlockKind::Leaf { .. } => {}
        }
    }
}

/// Classifies an edit transaction for undo-history coalescing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryMergeGroup {
    /// Never merge with neighboring history entries.
    Atomic,
    /// Sequential character insertions inside a single block.
    Typing { block_id: BlockId },
    /// Sequential deletions inside a single block.
    Deleting { block_id: BlockId },
}

/// Opaque token capturing a specific state in a [`History`] timeline for clean vs. dirty tracking.
///
/// Obtained via [`History::savepoint`] or [`History::mark_saved`] and queried with
/// [`History::is_at_savepoint`] / [`History::is_dirty_since`]. Remains accurate across undo, redo,
/// coalesced typing bursts, merged compound edits, branching timelines, and replaced documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HistorySavepoint {
    pub(super) history_id: u64,
    pub(super) state_id: u64,
}

static NEXT_HISTORY_ID: AtomicU64 = AtomicU64::new(1);

struct HistoryEntry {
    inverse: Transaction,
    group: HistoryMergeGroup,
    timestamp: HistoryInstant,
    state_before: u64,
    state_after: u64,
}

struct RedoEntry {
    transaction: Transaction,
    state_before: u64,
    state_after: u64,
}

const DEFAULT_COALESCE_WINDOW: Duration = Duration::from_millis(500);

/// Coalesced undo/redo history stack tracking reversible [`Transaction`] entries.
pub struct History {
    pub(super) history_id: u64,
    pub(super) current_state: u64,
    pub(super) next_state_id: u64,
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<RedoEntry>,
    pub(super) coalesce_window: Duration,
    pub(super) coalescing_broken: bool,
}

impl Default for History {
    fn default() -> Self {
        Self {
            history_id: NEXT_HISTORY_ID.fetch_add(1, Ordering::Relaxed),
            current_state: 0,
            next_state_id: 1,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            coalesce_window: DEFAULT_COALESCE_WINDOW,
            coalescing_broken: false,
        }
    }
}

impl History {
    pub(super) fn alloc_state_id(&mut self) -> u64 {
        let id = self.next_state_id;
        self.next_state_id = self.next_state_id.wrapping_add(1);
        id
    }

    /// Returns an opaque [`HistorySavepoint`] representing the current document state.
    pub fn savepoint(&self) -> HistorySavepoint {
        HistorySavepoint {
            history_id: self.history_id,
            state_id: self.current_state,
        }
    }

    /// Breaks undo coalescing and returns a [`HistorySavepoint`] for the current document state
    /// so subsequent edits do not coalesce across the saved boundary.
    pub fn mark_saved(&mut self) -> HistorySavepoint {
        self.break_coalescing();
        self.savepoint()
    }

    /// Returns `true` when this history is currently at the exact state captured by `savepoint`.
    pub fn is_at_savepoint(&self, savepoint: HistorySavepoint) -> bool {
        self.history_id == savepoint.history_id && self.current_state == savepoint.state_id
    }

    /// Returns `true` when the current state differs from `savepoint`.
    pub fn is_dirty_since(&self, savepoint: HistorySavepoint) -> bool {
        !self.is_at_savepoint(savepoint)
    }

    /// Overrides the maximum interval between sequential edits in the same merge group.
    pub fn with_coalesce_window(mut self, window: Duration) -> Self {
        self.coalesce_window = window;
        self
    }

    /// Prevents the next recorded transaction from coalescing with the previous undo entry.
    pub fn break_coalescing(&mut self) {
        self.coalescing_broken = true;
    }

    /// Pushes an atomic (non-coalescing) inverse transaction onto the undo stack.
    pub fn push_inverse(&mut self, inverse: Transaction) {
        self.push_inverse_grouped_at(inverse, HistoryMergeGroup::Atomic, HistoryInstant::now());
    }

    /// Pushes an inverse transaction with coalescing metadata using the current clock time.
    pub fn push_inverse_grouped(&mut self, inverse: Transaction, group: HistoryMergeGroup) {
        self.push_inverse_grouped_at(inverse, group, HistoryInstant::now());
    }

    /// Pushes an inverse transaction at an explicit `timestamp` (deterministic for unit tests).
    pub fn push_inverse_grouped_at(
        &mut self,
        inverse: Transaction,
        group: HistoryMergeGroup,
        timestamp: HistoryInstant,
    ) {
        self.redo_stack.clear();

        let state_before = self.current_state;
        let state_after = self.alloc_state_id();

        let can_coalesce = !self.coalescing_broken
            && group != HistoryMergeGroup::Atomic
            && self.undo_stack.last().is_some_and(|previous| {
                previous.group == group
                    && timestamp.saturating_duration_since(previous.timestamp)
                        <= self.coalesce_window
            });

        if can_coalesce && let Some(previous) = self.undo_stack.last_mut() {
            // Execute the newer inverse first so undoing reverses edits in strict LIFO order.
            let mut combined_steps = inverse.steps;
            combined_steps.append(&mut previous.inverse.steps);
            previous.inverse.steps = combined_steps;
            if inverse.selection_before.is_some() {
                previous.inverse.selection_before = inverse.selection_before;
            }
            previous.timestamp = timestamp;
            previous.state_after = state_after;
        } else {
            self.undo_stack.push(HistoryEntry {
                inverse,
                group,
                timestamp,
                state_before,
                state_after,
            });
        }
        self.current_state = state_after;
        self.coalescing_broken = false;
    }

    /// Merges the top two undo entries into a single atomic entry so sequential compound actions
    /// (such as deleting a slash trigger and applying a block command) undo in one step.
    pub fn merge_last_two_into_atomic(&mut self) -> bool {
        if self.undo_stack.len() < 2 {
            return false;
        }
        let Some(newer) = self.undo_stack.pop() else {
            return false;
        };
        let Some(older) = self.undo_stack.last_mut() else {
            self.undo_stack.push(newer);
            return false;
        };
        let mut combined_steps = newer.inverse.steps;
        combined_steps.append(&mut older.inverse.steps);
        older.inverse.steps = combined_steps;
        if newer.inverse.selection_before.is_some() {
            older.inverse.selection_before = newer.inverse.selection_before;
        }
        older.group = HistoryMergeGroup::Atomic;
        older.timestamp = newer.timestamp;
        older.state_after = newer.state_after;
        self.coalescing_broken = true;
        true
    }

    pub fn undo(&mut self, doc: &mut Document) -> Option<(ChangeSet, Option<DocumentSelection>)> {
        let entry = self.undo_stack.pop()?;
        self.coalescing_broken = true;
        let target_sel = entry.inverse.selection_after.clone();
        let applied = doc.apply(entry.inverse);
        self.current_state = entry.state_before;
        self.redo_stack.push(RedoEntry {
            transaction: applied.inverse,
            state_before: entry.state_before,
            state_after: entry.state_after,
        });
        Some((applied.change_set, target_sel))
    }

    pub fn redo(&mut self, doc: &mut Document) -> Option<(ChangeSet, Option<DocumentSelection>)> {
        let entry = self.redo_stack.pop()?;
        self.coalescing_broken = true;
        let target_sel = entry.transaction.selection_after.clone();
        let applied = doc.apply(entry.transaction);
        self.current_state = entry.state_after;
        self.undo_stack.push(HistoryEntry {
            inverse: applied.inverse,
            group: HistoryMergeGroup::Atomic,
            timestamp: HistoryInstant::now(),
            state_before: entry.state_before,
            state_after: entry.state_after,
        });
        Some((applied.change_set, target_sel))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }
}
