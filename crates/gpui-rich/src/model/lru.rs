//! Pure-Rust, `O(1)` bounded LRU cache backed by an intrusive index slab.

use std::collections::HashMap;
use std::hash::Hash;

struct Node<K, V> {
    key: K,
    value: V,
    prev: Option<usize>,
    next: Option<usize>,
}

/// Fixed-capacity least-recently-used cache with `O(1)` lookup, promotion, and eviction.
pub(crate) struct LruCache<K, V> {
    map: HashMap<K, usize>,
    nodes: Vec<Option<Node<K, V>>>,
    free: Vec<usize>,
    head: Option<usize>,
    tail: Option<usize>,
    capacity: usize,
}

impl<K: Eq + Hash + Clone, V> LruCache<K, V> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            map: HashMap::new(),
            nodes: Vec::new(),
            free: Vec::new(),
            head: None,
            tail: None,
            capacity: capacity.max(1),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    #[allow(dead_code)]
    pub(crate) fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    #[allow(dead_code)]
    pub(crate) fn contains_key(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    pub(crate) fn peek(&self, key: &K) -> Option<&V> {
        let &index = self.map.get(key)?;
        self.nodes
            .get(index)
            .and_then(Option::as_ref)
            .map(|node| &node.value)
    }

    pub(crate) fn get(&mut self, key: &K) -> Option<&V> {
        let index = *self.map.get(key)?;
        self.move_to_front(index);
        self.nodes
            .get(index)
            .and_then(Option::as_ref)
            .map(|node| &node.value)
    }

    #[allow(dead_code)]
    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let index = *self.map.get(key)?;
        self.move_to_front(index);
        self.nodes
            .get_mut(index)
            .and_then(Option::as_mut)
            .map(|node| &mut node.value)
    }

    #[allow(dead_code)]
    pub(crate) fn touch(&mut self, key: &K) -> bool {
        let Some(&index) = self.map.get(key) else {
            return false;
        };
        self.move_to_front(index);
        true
    }

    /// Inserts `(key, value)` as most-recently used, returning any evicted LRU entry.
    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<(K, V)> {
        if let Some(&index) = self.map.get(&key) {
            if let Some(node) = self.nodes.get_mut(index).and_then(Option::as_mut) {
                node.value = value;
            }
            self.move_to_front(index);
            return None;
        }

        let evicted = if self.map.len() >= self.capacity {
            self.pop_lru()
        } else {
            None
        };

        let index = if let Some(slot) = self.free.pop() {
            self.nodes[slot] = Some(Node {
                key: key.clone(),
                value,
                prev: None,
                next: self.head,
            });
            slot
        } else {
            let slot = self.nodes.len();
            self.nodes.push(Some(Node {
                key: key.clone(),
                value,
                prev: None,
                next: self.head,
            }));
            slot
        };

        if let Some(old_head) = self.head
            && let Some(node) = self.nodes.get_mut(old_head).and_then(Option::as_mut)
        {
            node.prev = Some(index);
        } else {
            self.tail = Some(index);
        }
        self.head = Some(index);
        self.map.insert(key, index);
        evicted
    }

    pub(crate) fn remove(&mut self, key: &K) -> Option<V> {
        let index = self.map.remove(key)?;
        self.unlink(index);
        let node = self.nodes.get_mut(index).and_then(Option::take)?;
        self.free.push(index);
        Some(node.value)
    }

    pub(crate) fn pop_lru(&mut self) -> Option<(K, V)> {
        let tail_index = self.tail?;
        self.unlink(tail_index);
        let node = self.nodes.get_mut(tail_index).and_then(Option::take)?;
        self.map.remove(&node.key);
        self.free.push(tail_index);
        Some((node.key, node.value))
    }

    pub(crate) fn retain(&mut self, mut predicate: impl FnMut(&K, &V) -> bool) {
        let mut current = self.head;
        while let Some(index) = current {
            let (next, keep) = match self.nodes.get(index).and_then(Option::as_ref) {
                Some(node) => (node.next, predicate(&node.key, &node.value)),
                None => break,
            };
            if !keep {
                self.unlink(index);
                if let Some(node) = self.nodes.get_mut(index).and_then(Option::take) {
                    self.map.remove(&node.key);
                    self.free.push(index);
                }
            }
            current = next;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.nodes.clear();
        self.free.clear();
        self.head = None;
        self.tail = None;
    }

    #[allow(dead_code)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.nodes
            .iter()
            .filter_map(|slot| slot.as_ref().map(|node| (&node.key, &node.value)))
    }

    fn move_to_front(&mut self, index: usize) {
        if self.head == Some(index) {
            return;
        }
        self.unlink(index);
        let old_head = self.head;
        if let Some(node) = self.nodes.get_mut(index).and_then(Option::as_mut) {
            node.prev = None;
            node.next = old_head;
        }
        if let Some(head_index) = old_head
            && let Some(node) = self.nodes.get_mut(head_index).and_then(Option::as_mut)
        {
            node.prev = Some(index);
        } else {
            self.tail = Some(index);
        }
        self.head = Some(index);
    }

    fn unlink(&mut self, index: usize) {
        let Some(node) = self.nodes.get(index).and_then(Option::as_ref) else {
            return;
        };
        let prev = node.prev;
        let next = node.next;

        if let Some(prev_index) = prev {
            if let Some(prev_node) = self.nodes.get_mut(prev_index).and_then(Option::as_mut) {
                prev_node.next = next;
            }
        } else {
            self.head = next;
        }

        if let Some(next_index) = next {
            if let Some(next_node) = self.nodes.get_mut(next_index).and_then(Option::as_mut) {
                next_node.prev = prev;
            }
        } else {
            self.tail = prev;
        }

        if let Some(node) = self.nodes.get_mut(index).and_then(Option::as_mut) {
            node.prev = None;
            node.next = None;
        }
    }
}
