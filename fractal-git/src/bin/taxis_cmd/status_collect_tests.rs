use super::{entry_is_racy_nanos, stat_cache_matches_nanos, stat_matches, StatProbeConfig};
use fg_core::models::{FileMode, IndexStage, Oid};
use fg_index::entry::EntryStat;
use fg_index::IndexEntry;

fn sample_entry(sec: i64, nsec: u32, size: u64) -> IndexEntry {
    IndexEntry {
        path: "a.txt".to_owned(),
        mode: FileMode::RegularFile,
        oid: Oid::ZERO,
        stage: IndexStage::Normal,
        size,
        mtime_seconds: sec,
        mtime_nanos: nsec,
        ctime_seconds: 0,
        ctime_nanos: 0,
        dev: 0,
        ino: 0,
        assume_valid: false,
        skip_worktree: false,
        intent_to_add: false,
    }
}

#[test]
fn whole_second_racy_rule_catches_same_second_edits_and_accepts_strictly_older_entries() {
    let entry_ns = sample_entry(100, 200_000_000, 4);
    assert!(
        !stat_cache_matches_nanos(
            &entry_ns,
            4,
            Some((100, 200_000_000)),
            Some((100, 500_000_000)),
        ),
        "same-second timestamps must stay racy under Git whole-second rule"
    );
    assert!(stat_cache_matches_nanos(
        &entry_ns,
        4,
        Some((100, 200_000_000)),
        Some((101, 0)),
    ));
    assert!(!stat_cache_matches_nanos(
        &entry_ns,
        4,
        Some((100, 250_000_000)),
        Some((101, 0)),
    ));

    let coarse = sample_entry(99, 0, 4);
    assert!(stat_cache_matches_nanos(
        &coarse,
        4,
        Some((99, 0)),
        Some((100, 0)),
    ));
    assert!(entry_is_racy_nanos(
        &sample_entry(100, 0, 4),
        Some((100, 500_000_000))
    ));
}

#[test]
fn stat_matches_respects_ctime_and_nonzero_inode() {
    let mut entry = sample_entry(100, 50, 12);
    entry.ctime_seconds = 100;
    entry.ctime_nanos = 50;
    entry.ino = 42;
    entry.dev = 7;

    let mut live = EntryStat {
        size: 12,
        mtime_seconds: 100,
        mtime_nanos: 50,
        ctime_seconds: 101,
        ctime_nanos: 50,
        dev: 7,
        ino: 42,
    };
    let cfg_trust = StatProbeConfig {
        trust_exec: false,
        trust_ctime: true,
        allow_size_shortcut: false,
        index_timestamp: Some((200, 0)),
    };
    assert!(!stat_matches(&entry, &live, cfg_trust));

    let cfg_no_ctime = StatProbeConfig {
        trust_ctime: false,
        ..cfg_trust
    };
    assert!(stat_matches(&entry, &live, cfg_no_ctime));

    live.ctime_seconds = 100;
    live.ino = 99;
    assert!(!stat_matches(&entry, &live, cfg_trust));

    // On Windows `live.ino == 0` skips inode comparison cleanly.
    live.ino = 0;
    live.dev = 0;
    assert!(stat_matches(&entry, &live, cfg_trust));
}

#[test]
fn status_options_untracked_modes_pathspecs_sidecar_and_stat_refresh_work_end_to_end() {
    use super::super::common::CliContext;
    use super::super::native_index::StagingIndex;
    use super::super::repo_view::RepoView;
    use super::super::status::{StatusOptions, UntrackedMode};
    use super::super::status_sidecar::sidecar_path;
    use super::collect_status_entries_with_options;
    use fg_core::models::{compute_object_oid, ObjectKind};
    use fg_native::sections::meta::LayoutMode;
    use fg_native::RepoDocument;
    use std::fs;

    let dir = tempfile::tempdir().expect("tempdir");
    let work_root = dir.path();
    let taxis_dir = work_root.join(".taxis");
    fs::create_dir_all(taxis_dir.join("objects")).expect("objects");
    let doc = RepoDocument::for_new_repository(LayoutMode::Dev).expect("new repo doc");
    doc.publish_new(&fg_native::container_path(&taxis_dir))
        .expect("publish repo.txc");

    fs::create_dir_all(work_root.join("src")).expect("src dir");
    fs::create_dir_all(work_root.join("extra/nested")).expect("extra dir");
    let tracked_bytes = b"fn main() {}\n";
    fs::write(work_root.join("src/main.rs"), tracked_bytes).expect("write src/main.rs");
    fs::write(work_root.join("extra/nested/untracked.txt"), b"hello").expect("write untracked");
    fs::write(work_root.join("root_new.txt"), b"root").expect("write root_new");

    let tracked_oid = compute_object_oid(ObjectKind::Blob, tracked_bytes);
    // Deliberately write stale stat (mtime = 1) so status must streaming-hash and refresh INDX.
    let staged = IndexEntry {
        path: "src/main.rs".to_owned(),
        mode: FileMode::RegularFile,
        oid: tracked_oid,
        stage: IndexStage::Normal,
        size: tracked_bytes.len() as u64,
        mtime_seconds: 1,
        mtime_nanos: 0,
        ctime_seconds: 0,
        ctime_nanos: 0,
        dev: 0,
        ino: 0,
        assume_valid: false,
        skip_worktree: false,
        intent_to_add: false,
    };
    StagingIndex::save_atomic(&taxis_dir, &[staged]).expect("save index");

    let ctx = CliContext {
        git_dir: work_root.to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    let view = RepoView::open(&ctx).expect("open view");

    // 1. Default (-unormal): collapses `extra/` and lists `root_new.txt`, plus staged `A  src/main.rs`.
    let normal = collect_status_entries_with_options(&view, &StatusOptions::default())
        .expect("normal status");
    assert!(normal
        .iter()
        .any(|e| e.path == "src/main.rs" && e.code() == "A "));
    assert!(normal
        .iter()
        .any(|e| e.path == "extra/" && e.code() == "??"));
    assert!(normal
        .iter()
        .any(|e| e.path == "root_new.txt" && e.code() == "??"));
    assert!(
        sidecar_path(&taxis_dir).is_file(),
        "worktree.txw sidecar persisted"
    );

    // 2. -uall expands `extra/` to individual file `extra/nested/untracked.txt`.
    let all = collect_status_entries_with_options(
        &view,
        &StatusOptions {
            untracked: UntrackedMode::All,
            pathspecs: Vec::new(),
        },
    )
    .expect("uall status");
    assert!(all
        .iter()
        .any(|e| e.path == "extra/nested/untracked.txt" && e.code() == "??"));
    assert!(!all.iter().any(|e| e.path == "extra/"));

    // 3. -uno omits all untracked paths.
    let no_untr = collect_status_entries_with_options(
        &view,
        &StatusOptions {
            untracked: UntrackedMode::No,
            pathspecs: Vec::new(),
        },
    )
    .expect("uno status");
    assert!(no_untr.iter().all(|e| !e.is_untracked()));

    // 4. Pathspec pruning restricts results to matching subtree/file only.
    let scoped = collect_status_entries_with_options(
        &view,
        &StatusOptions {
            untracked: UntrackedMode::Normal,
            pathspecs: vec!["extra/nested/untracked.txt".to_owned()],
        },
    )
    .expect("scoped status");
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].path, "extra/nested/untracked.txt");
    assert_eq!(scoped[0].code(), "??");
}
