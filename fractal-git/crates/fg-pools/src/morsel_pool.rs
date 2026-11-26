//! Module: fg-pools — DuckDB-Style Morsel-Driven Parallelism
//! File Path: crates/fg-pools/src/morsel_pool.rs
//! Architecture Role: Lock-free work-stealing parallel execution over contiguous slices using an
//!   atomic morsel-index cursor (`fetch_add(1, Ordering::Relaxed)`), eliminating `Mutex`
//!   contention on the hot dispatch path while preserving deterministic input-ordered output.
//! Dependencies & Triggers: Pure `std::thread::scope` + `std::sync::atomic`; zero external crates.
//! Responsibilities: Bounded worker clamping, single-thread zero-spawn fast path, deterministic
//!   chunk reordering by morsel start offset, and panic-safe `Result` variants.
//!
//! Domain Governance Rules: FGT-PRF-001, FGT-COR-001, FGT-LCK-001.

use std::num::NonZeroUsize;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Default number of elements claimed per atomic cursor advance.
pub const DEFAULT_MORSEL_SIZE: usize = 64;

/// Default upper bound on scoped worker threads spawned for a morsel batch.
pub const DEFAULT_MAX_WORKERS: usize = 8;

const PANIC_ERR_MSG: &str = "morsel pool worker panicked";

/// Computes `(morsel_size, worker_count)` clamped to hardware parallelism and batch size.
fn resolve_dispatch_shape(
    item_count: usize,
    morsel_size: usize,
    max_workers: usize,
) -> (usize, usize) {
    let morsel = morsel_size.max(1);
    let available = std::thread::available_parallelism()
        .map(NonZeroUsize::get)
        .unwrap_or(1)
        .max(1);
    let morsel_count = item_count.div_ceil(morsel);
    let workers = max_workers.clamp(1, available).min(morsel_count).max(1);
    (morsel, workers)
}

/// Runs all morsels sequentially on the caller thread without spawning OS threads.
fn run_sequential<T, R, F>(items: &[T], morsel: usize, op: &F) -> Vec<R>
where
    F: Fn(usize, &[T]) -> Vec<R>,
{
    if items.len() <= morsel {
        return op(0, items);
    }
    let mut output = Vec::new();
    let mut offset = 0usize;
    while offset < items.len() {
        let end = offset.saturating_add(morsel).min(items.len());
        let chunk_result = op(offset, &items[offset..end]);
        output.extend(chunk_result);
        offset = end;
    }
    output
}

/// Worker loop claiming `[start..end)` morsels via an atomic morsel-index cursor until exhausted.
fn execute_worker_morsels<T, R, F>(
    items: &[T],
    cursor: &AtomicUsize,
    shape: (usize, usize),
    op: &F,
) -> Vec<(usize, Vec<R>)>
where
    F: Fn(usize, &[T]) -> Vec<R>,
{
    let (morsel, workers) = shape;
    let total_morsels = items.len().div_ceil(morsel);
    let estimated_per_worker = total_morsels.div_ceil(workers);
    let mut local_chunks = Vec::with_capacity(estimated_per_worker);
    loop {
        let morsel_idx = cursor.fetch_add(1, Ordering::Relaxed);
        if morsel_idx >= total_morsels {
            break;
        }
        let start = morsel_idx * morsel;
        let end = start.saturating_add(morsel).min(items.len());
        let chunk_result = op(start, &items[start..end]);
        local_chunks.push((start, chunk_result));
    }
    local_chunks
}

/// Sorts worker chunk batches by starting offset and flattens into deterministic input order.
fn flatten_ordered_chunks<R>(mut collected: Vec<(usize, Vec<R>)>) -> Vec<R> {
    collected.sort_unstable_by_key(|(start, _)| *start);
    let total_len: usize = collected.iter().map(|(_, chunk)| chunk.len()).sum();
    let mut ordered = Vec::with_capacity(total_len);
    for (_, chunk) in collected {
        ordered.extend(chunk);
    }
    ordered
}

/// Executes `op` in parallel across morsels of `items`, returning `Err` if any worker panics.
///
/// Uses a lock-free `AtomicUsize` cursor so workers never contend on a `Mutex` while claiming
/// work. When `workers <= 1`, executes directly on the caller thread with zero thread spawns.
///
/// # Errors
///
/// Returns `Err` if any worker (or single-thread fallback invocation) panics.
pub fn try_run_morsel_parallel<T, R, F>(
    items: &[T],
    morsel_size: usize,
    max_workers: usize,
    op: F,
) -> Result<Vec<R>, &'static str>
where
    T: Sync,
    R: Send,
    F: Fn(usize, &[T]) -> Vec<R> + Sync,
{
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let (morsel, workers) = resolve_dispatch_shape(items.len(), morsel_size, max_workers);
    if workers <= 1 {
        return catch_unwind(AssertUnwindSafe(|| run_sequential(items, morsel, &op)))
            .map_err(|_| PANIC_ERR_MSG);
    }

    let cursor = AtomicUsize::new(0);
    let op_ref = &op;
    let cursor_ref = &cursor;
    let total_morsels = items.len().div_ceil(morsel);
    let mut all_chunks: Vec<(usize, Vec<R>)> = Vec::with_capacity(total_morsels);
    let mut had_panic = false;

    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let handle = scope.spawn(move || {
                catch_unwind(AssertUnwindSafe(|| {
                    execute_worker_morsels(items, cursor_ref, (morsel, workers), op_ref)
                }))
            });
            handles.push(handle);
        }
        for handle in handles {
            match handle.join() {
                Ok(Ok(worker_chunks)) => all_chunks.extend(worker_chunks),
                Ok(Err(_)) | Err(_) => had_panic = true,
            }
        }
    });

    if had_panic {
        return Err(PANIC_ERR_MSG);
    }
    Ok(flatten_ordered_chunks(all_chunks))
}

/// Executes `op` in parallel across morsels of `items`, returning results in deterministic input
/// order and propagating any worker panic cleanly.
pub fn run_morsel_parallel<T, R, F>(
    items: &[T],
    morsel_size: usize,
    max_workers: usize,
    op: F,
) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(usize, &[T]) -> Vec<R> + Sync,
{
    if items.is_empty() {
        return Vec::new();
    }
    let (morsel, workers) = resolve_dispatch_shape(items.len(), morsel_size, max_workers);
    if workers <= 1 {
        return run_sequential(items, morsel, &op);
    }

    let cursor = AtomicUsize::new(0);
    let op_ref = &op;
    let cursor_ref = &cursor;
    let total_morsels = items.len().div_ceil(morsel);
    let mut all_chunks: Vec<(usize, Vec<R>)> = Vec::with_capacity(total_morsels);
    let mut first_panic = None;

    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let handle = scope.spawn(move || {
                execute_worker_morsels(items, cursor_ref, (morsel, workers), op_ref)
            });
            handles.push(handle);
        }
        for handle in handles {
            match handle.join() {
                Ok(worker_chunks) => all_chunks.extend(worker_chunks),
                Err(payload) => {
                    if first_panic.is_none() {
                        first_panic = Some(payload);
                    }
                }
            }
        }
    });

    if let Some(payload) = first_panic {
        resume_unwind(payload);
    }
    flatten_ordered_chunks(all_chunks)
}

/// Maps `map_fn` over every element of `items` using morsel-driven parallelism, preserving exact
/// 1:1 input order and returning `Err` if any worker panics.
///
/// # Errors
///
/// Returns `Err` if any worker invocation panics.
pub fn map_morsel_parallel<T, R, F>(
    items: &[T],
    morsel_size: usize,
    max_workers: usize,
    map_fn: F,
) -> Result<Vec<R>, &'static str>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    try_run_morsel_parallel(items, morsel_size, max_workers, |_, slice| {
        let mut mapped = Vec::with_capacity(slice.len());
        for element in slice {
            mapped.push(map_fn(element));
        }
        mapped
    })
}

#[cfg(test)]
#[path = "morsel_pool_tests.rs"]
mod tests;
