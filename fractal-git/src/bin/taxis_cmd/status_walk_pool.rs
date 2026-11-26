//! Module: taxis_cmd::status_walk_pool — Multi-Depth Work-Stealing Directory Pool
//! File Path: src/bin/taxis_cmd/status_walk_pool.rs
//! Architecture Role: Executes dynamic directory-traversal tasks across bounded scoped threads
//!   without external crates, letting deep single-root repositories fan out across all CPU cores.
//! Dependencies & Triggers: Consumed by `status_walk_subtree` and `status_untracked`.
//! Responsibilities: Panic-safe active-worker accounting, single-child local continuation,
//!   early-exit abort propagation, and single-thread fast path.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

use fg_core::error::{FractalError, FractalResult};

struct SharedQueueState<T> {
    queue: VecDeque<T>,
    active_workers: usize,
    aborted: bool,
}

struct SharedQueue<T> {
    state: Mutex<SharedQueueState<T>>,
    ready: Condvar,
}

impl<T> SharedQueue<T> {
    fn new(initial: Vec<T>) -> Self {
        Self {
            state: Mutex::new(SharedQueueState {
                queue: VecDeque::from(initial),
                active_workers: 0,
                aborted: false,
            }),
            ready: Condvar::new(),
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, SharedQueueState<T>> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

struct ActiveWorkerGuard<'a, T> {
    shared: &'a SharedQueue<T>,
    active: bool,
}

impl<'a, T> ActiveWorkerGuard<'a, T> {
    fn acquire(&mut self, stop_flag: Option<&AtomicBool>) -> Option<T> {
        let mut guard = self.shared.lock_state();
        loop {
            if guard.aborted || stop_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                self.release_locked(&mut guard);
                guard.aborted = true;
                self.shared.ready.notify_all();
                return None;
            }
            if let Some(task) = guard.queue.pop_front() {
                if !self.active {
                    guard.active_workers += 1;
                    self.active = true;
                }
                return Some(task);
            }
            self.release_locked(&mut guard);
            if guard.active_workers == 0 {
                self.shared.ready.notify_all();
                return None;
            }
            guard = self
                .shared
                .ready
                .wait(guard)
                .unwrap_or_else(|p| p.into_inner());
        }
    }

    fn release_locked(&mut self, guard: &mut SharedQueueState<T>) {
        if self.active {
            guard.active_workers = guard.active_workers.saturating_sub(1);
            self.active = false;
        }
    }

    fn push_siblings(&self, siblings: &mut Vec<T>) {
        if siblings.is_empty() {
            return;
        }
        let mut guard = self.shared.lock_state();
        if !guard.aborted {
            guard.queue.extend(siblings.drain(..));
            self.shared.ready.notify_all();
        } else {
            siblings.clear();
        }
    }

    fn mark_aborted(&mut self) {
        let mut guard = self.shared.lock_state();
        guard.aborted = true;
        self.release_locked(&mut guard);
        self.shared.ready.notify_all();
    }
}

impl<T> Drop for ActiveWorkerGuard<'_, T> {
    fn drop(&mut self) {
        if self.active {
            self.mark_aborted();
        }
    }
}

/// Runs `initial_tasks` across up to `max_workers` scoped threads with dynamic child spawning.
///
/// Each invocation of `process` receives `(task, &mut local_state, &mut child_tasks)`. Newly
/// appended `child_tasks` are stolen by idle workers; one child stays local to minimize contention.
/// Stops early without deadlock whenever `stop_flag` becomes `true` or `process` returns `Err`.
pub(super) fn run_dir_work_queue<T, S, Init, Process>(
    initial_tasks: Vec<T>,
    max_workers: usize,
    stop_flag: Option<&AtomicBool>,
    init_state: Init,
    process: Process,
) -> FractalResult<Vec<S>>
where
    T: Send,
    S: Send,
    Init: Fn() -> S + Sync,
    Process: Fn(T, &mut S, &mut Vec<T>) -> FractalResult<()> + Sync,
{
    if initial_tasks.is_empty() {
        return Ok(Vec::new());
    }
    let worker_count = std::thread::available_parallelism()
        .map(|parallel| parallel.get())
        .unwrap_or(1)
        .clamp(1, max_workers.max(1));
    if worker_count <= 1 {
        return run_single_threaded(initial_tasks, stop_flag, init_state, process);
    }

    let shared = SharedQueue::new(initial_tasks);
    let mut outputs = Vec::with_capacity(worker_count);
    std::thread::scope(|scope| -> FractalResult<()> {
        let handles: Vec<_> = (0..worker_count)
            .map(|_| {
                let (shared_ref, init_ref, process_ref) = (&shared, &init_state, &process);
                scope.spawn(move || run_worker_loop(shared_ref, stop_flag, init_ref, process_ref))
            })
            .collect();
        let mut first_err: Option<FractalError> = None;
        for handle in handles {
            match handle.join() {
                Ok(Ok(local_out)) => outputs.push(local_out),
                Ok(Err(worker_err)) => first_err = first_err.or(Some(worker_err)),
                Err(_) => {
                    first_err = first_err.or_else(|| {
                        Some(FractalError::CorruptStore(
                            "walk worker panicked".to_owned(),
                        ))
                    })
                }
            }
        }
        first_err.map_or(Ok(()), Err)
    })?;
    Ok(outputs)
}

fn run_single_threaded<T, S, Init, Process>(
    mut stack: Vec<T>,
    stop_flag: Option<&AtomicBool>,
    init_state: Init,
    process: Process,
) -> FractalResult<Vec<S>>
where
    Init: Fn() -> S,
    Process: Fn(T, &mut S, &mut Vec<T>) -> FractalResult<()>,
{
    let mut local_state = init_state();
    stack.reverse();
    let mut spawned: Vec<T> = Vec::with_capacity(16);
    while let Some(task) = stack.pop() {
        if stop_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            break;
        }
        spawned.clear();
        process(task, &mut local_state, &mut spawned)?;
        while let Some(child) = spawned.pop() {
            stack.push(child);
        }
    }
    Ok(vec![local_state])
}

fn run_worker_loop<T, S, Init, Process>(
    shared: &SharedQueue<T>,
    stop_flag: Option<&AtomicBool>,
    init_state: &Init,
    process: &Process,
) -> FractalResult<S>
where
    Init: Fn() -> S,
    Process: Fn(T, &mut S, &mut Vec<T>) -> FractalResult<()>,
{
    let mut local_state = init_state();
    let mut guard = ActiveWorkerGuard {
        shared,
        active: false,
    };
    let mut spawned: Vec<T> = Vec::with_capacity(16);
    while let Some(mut current_task) = guard.acquire(stop_flag) {
        loop {
            if stop_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                guard.mark_aborted();
                return Ok(local_state);
            }
            spawned.clear();
            if let Err(err) = process(current_task, &mut local_state, &mut spawned) {
                guard.mark_aborted();
                return Err(err);
            }
            let Some(next_local) = spawned.pop() else {
                break;
            };
            guard.push_siblings(&mut spawned);
            current_task = next_local;
        }
    }
    Ok(local_state)
}

#[cfg(test)]
#[path = "status_walk_pool_tests.rs"]
mod tests;
