//! Back/forward navigation history stack for cross-note and heading link jumps.

use crate::storage::{DocumentLocation, StorageLocation, VfsPath};

const DEFAULT_MAX_HISTORY_ENTRIES: usize = 100;

/// A recorded document location used for back/forward navigation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationLocation {
    pub location: Option<DocumentLocation>,
    pub tab_id: Option<u64>,
    pub source_offset: usize,
}

/// Bounded back/forward navigation stack maintained by [`crate::RichmarkApp`].
#[derive(Clone, Debug)]
pub struct NavigationHistory {
    back_stack: Vec<NavigationLocation>,
    forward_stack: Vec<NavigationLocation>,
    max_entries: usize,
}

impl Default for NavigationHistory {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_HISTORY_ENTRIES)
    }
}

impl NavigationHistory {
    /// Creates an empty navigation history retaining up to `max_entries` entries per stack.
    pub const fn new(max_entries: usize) -> Self {
        Self {
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            max_entries,
        }
    }

    /// Records `origin` before jumping to a new destination, clearing the forward stack.
    pub fn record_jump(&mut self, origin: NavigationLocation) {
        if self.back_stack.last() == Some(&origin) {
            self.forward_stack.clear();
            return;
        }
        self.back_stack.push(origin);
        if self.back_stack.len() > self.max_entries {
            let overflow = self.back_stack.len() - self.max_entries;
            self.back_stack.drain(..overflow);
        }
        self.forward_stack.clear();
    }

    /// Pops the most recent back location while pushing `current` onto the forward stack.
    pub fn go_back(&mut self, current: NavigationLocation) -> Option<NavigationLocation> {
        let target = self.back_stack.pop()?;
        if self.forward_stack.last() != Some(&current) {
            self.forward_stack.push(current);
            if self.forward_stack.len() > self.max_entries {
                let overflow = self.forward_stack.len() - self.max_entries;
                self.forward_stack.drain(..overflow);
            }
        }
        Some(target)
    }

    /// Pops the most recent forward location while pushing `current` onto the back stack.
    pub fn go_forward(&mut self, current: NavigationLocation) -> Option<NavigationLocation> {
        let target = self.forward_stack.pop()?;
        if self.back_stack.last() != Some(&current) {
            self.back_stack.push(current);
            if self.back_stack.len() > self.max_entries {
                let overflow = self.back_stack.len() - self.max_entries;
                self.back_stack.drain(..overflow);
            }
        }
        Some(target)
    }

    /// Returns whether a back jump is available.
    pub fn can_go_back(&self) -> bool {
        !self.back_stack.is_empty()
    }

    /// Returns whether a forward jump is available.
    pub fn can_go_forward(&self) -> bool {
        !self.forward_stack.is_empty()
    }

    /// Remaps recorded locations after a file or directory rename or move inside `storage`.
    pub fn remap_renamed_paths(
        &mut self,
        storage: &StorageLocation,
        old_path: &VfsPath,
        new_path: &VfsPath,
    ) {
        for entry in self
            .back_stack
            .iter_mut()
            .chain(self.forward_stack.iter_mut())
        {
            if let Some(location) = entry.location.as_ref()
                && let Some(remapped) = location.remap_renamed(storage, old_path, new_path)
            {
                entry.location = Some(remapped);
            }
        }
    }

    /// Clears both back and forward history stacks.
    pub fn clear(&mut self) {
        self.back_stack.clear();
        self.forward_stack.clear();
    }
}
