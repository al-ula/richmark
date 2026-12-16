//! Background coalescing writer for native settings, keymap, state, and recovery snapshots.

use super::native;
use super::session::NativeStatePlan;
use super::{AppSettings, AppState, KeymapConfig, RecoverySnapshot};
use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex, OnceLock};

#[derive(Default)]
struct PendingStateWork {
    state: Option<AppState>,
    save_snapshots: HashMap<String, RecoverySnapshot>,
    remove_snapshot_ids: HashSet<String>,
    active_recovery_ids: Option<HashSet<String>>,
}

impl PendingStateWork {
    fn is_empty(&self) -> bool {
        self.state.is_none()
            && self.save_snapshots.is_empty()
            && self.remove_snapshot_ids.is_empty()
            && self.active_recovery_ids.is_none()
    }

    fn merge(&mut self, plan: NativeStatePlan) {
        for remove_id in plan.remove_snapshot_ids {
            self.save_snapshots.remove(&remove_id);
            self.remove_snapshot_ids.insert(remove_id);
        }
        for snapshot in plan.save_snapshots {
            self.remove_snapshot_ids.remove(&snapshot.id);
            self.save_snapshots.insert(snapshot.id.clone(), snapshot);
        }
        self.active_recovery_ids = Some(plan.active_recovery_ids);
        self.state = Some(plan.state);
    }

    fn clear(&mut self) {
        self.state = None;
        self.save_snapshots.clear();
        self.remove_snapshot_ids.clear();
        self.active_recovery_ids = None;
    }
}

#[derive(Default)]
struct WorkerQueue {
    settings: Option<AppSettings>,
    keymap: Option<KeymapConfig>,
    state_work: PendingStateWork,
    writing: bool,
}

impl WorkerQueue {
    fn has_work(&self) -> bool {
        self.settings.is_some() || self.keymap.is_some() || !self.state_work.is_empty()
    }
}

struct PersistenceWorker {
    queue: Mutex<WorkerQueue>,
    wake_worker: Condvar,
    idle_condvar: Condvar,
}

static WORKER: OnceLock<PersistenceWorker> = OnceLock::new();

fn worker() -> &'static PersistenceWorker {
    WORKER.get_or_init(|| {
        let state = PersistenceWorker {
            queue: Mutex::new(WorkerQueue::default()),
            wake_worker: Condvar::new(),
            idle_condvar: Condvar::new(),
        };
        if let Err(error) = std::thread::Builder::new()
            .name("richmark-persist".to_owned())
            .spawn(worker_loop)
        {
            eprintln!("richmark: failed to spawn persistence thread: {error}");
        }
        state
    })
}

fn worker_loop() {
    let instance = worker();
    loop {
        let (settings, keymap, state_work) = {
            let mut guard = match instance.queue.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            while !guard.has_work() {
                guard.writing = false;
                instance.idle_condvar.notify_all();
                guard = match instance.wake_worker.wait(guard) {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
            }
            guard.writing = true;
            let settings = guard.settings.take();
            let keymap = guard.keymap.take();
            let state_work = std::mem::take(&mut guard.state_work);
            (settings, keymap, state_work)
        };

        if let Some(settings) = settings {
            native::save_settings(&settings);
        }
        if let Some(keymap) = keymap {
            native::save_keymap(&keymap);
        }
        execute_state_work(&state_work);
    }
}

fn execute_state_work(work: &PendingStateWork) {
    for snapshot in work.save_snapshots.values() {
        native::save_recovery_snapshot(snapshot);
    }
    for previous_id in &work.remove_snapshot_ids {
        native::remove_recovery_snapshot(previous_id);
    }
    if let Some(active_ids) = &work.active_recovery_ids {
        native::prune_recovery_snapshots(active_ids);
    }
    if let Some(state) = &work.state {
        native::save_state(state);
    }
}

pub(super) fn enqueue_settings(settings: AppSettings) {
    let instance = worker();
    let mut guard = match instance.queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.settings = Some(settings);
    instance.wake_worker.notify_one();
}

pub(super) fn enqueue_keymap(keymap: KeymapConfig) {
    let instance = worker();
    let mut guard = match instance.queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.keymap = Some(keymap);
    instance.wake_worker.notify_one();
}

pub(super) fn enqueue_state_plan(plan: NativeStatePlan) {
    let instance = worker();
    let mut guard = match instance.queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.state_work.merge(plan);
    instance.wake_worker.notify_one();
}

/// Waits for any in-flight background write to finish, discards superseded queued state work,
/// and writes `plan` synchronously before process teardown.
pub(super) fn flush_and_write_clean_shutdown(plan: NativeStatePlan) {
    if let Some(instance) = WORKER.get() {
        let mut guard = match instance.queue.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.state_work.clear();
        while guard.writing || guard.has_work() {
            guard = match instance.idle_condvar.wait(guard) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }

    let mut work = PendingStateWork::default();
    work.merge(plan);
    execute_state_work(&work);
}
