use super::run_dir_work_queue;
use fg_core::error::FractalError;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[test]
fn fans_out_nested_tree_and_handles_early_stop_and_errors() {
    let visited = AtomicUsize::new(0);
    let outputs = run_dir_work_queue(
        vec![(0u32, 0u32)],
        4,
        None,
        Vec::<u32>::new,
        |(depth, node_id), bucket, children| {
            visited.fetch_add(1, Ordering::Relaxed);
            bucket.push(node_id);
            if depth < 3 {
                for branch in 0..3 {
                    children.push((depth + 1, node_id * 10 + branch + 1));
                }
            }
            Ok(())
        },
    )
    .expect("queue run");
    let total: usize = outputs.iter().map(Vec::len).sum();
    assert_eq!(total, 40);
    assert_eq!(visited.load(Ordering::Relaxed), 40);

    let stop = AtomicBool::new(false);
    let _ = run_dir_work_queue(
        vec![1u32, 2, 3, 4],
        4,
        Some(&stop),
        || 0usize,
        |v, c, ch| {
            *c += 1;
            if v == 2 {
                stop.store(true, Ordering::Release);
            } else if v < 50 {
                ch.push(v + 10);
            }
            Ok(())
        },
    )
    .expect("early stop");
    assert!(stop.load(Ordering::Acquire));

    let err = run_dir_work_queue(
        vec![1u32, 2, 3],
        4,
        None,
        || (),
        |v, _, _| {
            if v == 2 {
                Err(FractalError::CorruptStore("boom".to_owned()))
            } else {
                Ok(())
            }
        },
    );
    assert!(err.is_err());
}
