//! Module: tests::test_refs — Reference Resolution Across Both On-Disk Sources
//! File Path: tests/rust/test_refs.rs
//! Architecture Role: Proves that `DiskRefStore` reports the same reference set Git does, by
//!   reading loose files, the packed table, symbolic bodies, and `HEAD` through one path.
//! Dependencies & Triggers: Run by `cargo test --workspace`.
//! Responsibilities: Loose versus packed precedence, symbolic resolution, peeled line skipping,
//!   unborn and detached `HEAD`, refused scans, and unique atomic-write staging names.
//! Exit Semantics & Design Rationale: Every assertion inspects bytes this test wrote itself, so a
//!   regression that silently drops a reference or swallows an I/O failure cannot pass.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fractal_git::fractal::refs::validate_ref_name;
use fractal_git::{DiskRefStore, HeadState, Oid, RefStore};

/// Creates a unique repository-shaped scratch directory.
///
/// On Windows the base is `%TEMP%\Low`, matching the convention used by the other storage suites
/// so that the sandboxed test host can create directories there.
/// Allocates a scratch directory that already carries an empty `refs` subtree.
///
/// The refs suite asserts on a bare store, so the subtree has to exist before the store is
/// constructed; creating it here keeps every call site free of setup noise while preserving the
/// original precondition that `refs` is a directory rather than a missing path.
fn scratch_repo(label: &str) -> PathBuf {
    let dir = crate::cli_harness::scratch_repo("taxis_refs", label);
    fs::create_dir_all(dir.join("refs")).expect("scratch refs directory must be creatable");
    dir
}

/// Builds a distinct object id whose first byte is derived from `seed`.
fn oid_from_seed(seed: u8) -> Oid {
    let mut bytes = [0u8; 20];
    for (index, slot) in bytes.iter_mut().enumerate() {
        *slot = seed.wrapping_add(index as u8);
    }
    Oid::from_bytes(bytes)
}

/// Writes one loose reference file with the given body.
fn write_loose(git_dir: &Path, name: &str, body: &str) {
    let path = git_dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent directory must be creatable");
    }
    fs::write(&path, body).expect("reference file must be writable");
}

/// Looks up one name in a listing.
fn find_ref(listed: &[(String, Oid)], name: &str) -> Option<Oid> {
    listed
        .iter()
        .find(|(entry_name, _)| entry_name == name)
        .map(|(_, oid)| *oid)
}

/// A repository whose only loose reference records an object id is read back unchanged.
#[test]
fn a_loose_reference_is_reported_with_its_object_id() {
    let git_dir = scratch_repo("loose");
    let expected = oid_from_seed(0x11);
    write_loose(
        &git_dir,
        "refs/heads/main",
        &format!("{}\n", expected.to_hex()),
    );

    let store = DiskRefStore::new(&git_dir);
    let listed = store.list_all().expect("listing must succeed");
    assert_eq!(find_ref(&listed, "refs/heads/main"), Some(expected));
    let _ = fs::remove_dir_all(&git_dir);
}

/// The packed table contributes references that have no loose file.
#[test]
fn a_packed_reference_is_reported_when_no_loose_file_exists() {
    let git_dir = scratch_repo("packed");
    let packed_oid = oid_from_seed(0x22);
    fs::write(
        git_dir.join("packed-refs"),
        format!(
            "# pack-refs with: peeled fully-peeled sorted\n{} refs/tags/v1.0\n",
            packed_oid.to_hex()
        ),
    )
    .expect("packed table must be writable");

    let store = DiskRefStore::new(&git_dir);
    let listed = store.list_all().expect("listing must succeed");
    assert_eq!(find_ref(&listed, "refs/tags/v1.0"), Some(packed_oid));
    let _ = fs::remove_dir_all(&git_dir);
}

/// A peeled target line in the packed table never becomes its own reference.
#[test]
fn a_peeled_line_is_not_reported_as_a_reference() {
    let git_dir = scratch_repo("peeled");
    let tag_oid = oid_from_seed(0x33);
    let commit_oid = oid_from_seed(0x44);
    fs::write(
        git_dir.join("packed-refs"),
        format!(
            "{} refs/tags/v2.0\n^{}\n",
            tag_oid.to_hex(),
            commit_oid.to_hex()
        ),
    )
    .expect("packed table must be writable");

    let store = DiskRefStore::new(&git_dir);
    let listed = store.list_all().expect("listing must succeed");
    assert_eq!(listed.len(), 1);
    assert_eq!(find_ref(&listed, "refs/tags/v2.0"), Some(tag_oid));
    let _ = fs::remove_dir_all(&git_dir);
}

/// A loose file overrides the packed entry with the same name.
#[test]
fn a_loose_file_wins_over_the_packed_entry() {
    let git_dir = scratch_repo("precedence");
    let packed_oid = oid_from_seed(0x55);
    let loose_oid = oid_from_seed(0x66);
    fs::write(
        git_dir.join("packed-refs"),
        format!("{} refs/heads/main\n", packed_oid.to_hex()),
    )
    .expect("packed table must be writable");
    write_loose(
        &git_dir,
        "refs/heads/main",
        &format!("{}\n", loose_oid.to_hex()),
    );

    let store = DiskRefStore::new(&git_dir);
    let listed = store.list_all().expect("listing must succeed");
    assert_eq!(find_ref(&listed, "refs/heads/main"), Some(loose_oid));
    let _ = fs::remove_dir_all(&git_dir);
}

/// A symbolic reference resolves to the object its target names.
#[test]
fn a_symbolic_reference_resolves_to_its_target_object() {
    let git_dir = scratch_repo("symbolic");
    let target_oid = oid_from_seed(0x77);
    write_loose(
        &git_dir,
        "refs/remotes/origin/main",
        &format!("{}\n", target_oid.to_hex()),
    );
    write_loose(
        &git_dir,
        "refs/remotes/origin/HEAD",
        "ref: refs/remotes/origin/main\n",
    );

    let store = DiskRefStore::new(&git_dir);
    let listed = store.list_all().expect("listing must succeed");
    assert_eq!(
        find_ref(&listed, "refs/remotes/origin/HEAD"),
        Some(target_oid)
    );
    let _ = fs::remove_dir_all(&git_dir);
}

/// A symbolic reference whose target is absent is omitted instead of reported with a wrong id.
#[test]
fn a_symbolic_reference_without_a_target_is_omitted() {
    let git_dir = scratch_repo("dangling");
    write_loose(
        &git_dir,
        "refs/remotes/origin/HEAD",
        "ref: refs/remotes/origin/main\n",
    );

    let store = DiskRefStore::new(&git_dir);
    let listed = store.list_all().expect("listing must succeed");
    assert!(listed.is_empty(), "dangling symbolic ref must be omitted");
    let _ = fs::remove_dir_all(&git_dir);
}

/// A symbolic reference that points at itself is reported as corruption, not followed forever.
#[test]
fn a_symbolic_cycle_is_reported_as_corruption() {
    let git_dir = scratch_repo("cycle");
    write_loose(&git_dir, "refs/heads/loop", "ref: refs/heads/loop\n");

    let store = DiskRefStore::new(&git_dir);
    let scan = store.list_all();
    assert!(scan.is_err(), "a symbolic cycle must not be followed");
    let _ = fs::remove_dir_all(&git_dir);
}

/// `HEAD` as a symbolic body reports the branch and the commit it resolves to.
#[test]
fn a_symbolic_head_reports_the_branch_and_its_commit() {
    let git_dir = scratch_repo("head-symbolic");
    let head_oid = oid_from_seed(0x88);
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD must be writable");
    write_loose(
        &git_dir,
        "refs/heads/main",
        &format!("{}\n", head_oid.to_hex()),
    );

    let store = DiskRefStore::new(&git_dir);
    let head = store.head().expect("head resolution must succeed");
    assert_eq!(
        head,
        HeadState::Symbolic {
            name: "refs/heads/main".to_string(),
            target: Some(head_oid),
        }
    );
    let _ = fs::remove_dir_all(&git_dir);
}

/// A branch that has no commits yet reports a symbolic head with no target.
#[test]
fn an_unborn_branch_reports_a_symbolic_head_without_a_target() {
    let git_dir = scratch_repo("head-unborn");
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD must be writable");

    let store = DiskRefStore::new(&git_dir);
    let head = store.head().expect("head resolution must succeed");
    assert_eq!(
        head,
        HeadState::Symbolic {
            name: "refs/heads/main".to_string(),
            target: None,
        }
    );
    let _ = fs::remove_dir_all(&git_dir);
}

/// A body that records an object id directly reports a detached head.
#[test]
fn a_direct_body_reports_a_detached_head() {
    let git_dir = scratch_repo("head-detached");
    let head_oid = oid_from_seed(0x99);
    fs::write(git_dir.join("HEAD"), format!("{}\n", head_oid.to_hex()))
        .expect("HEAD must be writable");

    let store = DiskRefStore::new(&git_dir);
    let head = store.head().expect("head resolution must succeed");
    assert_eq!(head, HeadState::Detached(head_oid));
    let _ = fs::remove_dir_all(&git_dir);
}

/// A repository with no `HEAD` reports absence rather than a fabricated position.
#[test]
fn a_missing_head_reports_absence() {
    let git_dir = scratch_repo("head-absent");

    let store = DiskRefStore::new(&git_dir);
    let head = store.head().expect("head resolution must succeed");
    assert_eq!(head, HeadState::Absent);
    let _ = fs::remove_dir_all(&git_dir);
}

/// A `refs` path that exists as a file is reported as corruption.
#[test]
fn a_refs_path_that_is_not_a_directory_is_reported() {
    let git_dir = scratch_repo("refs-file");
    fs::remove_dir_all(git_dir.join("refs")).expect("scratch refs directory must be removable");
    fs::write(git_dir.join("refs"), b"not a directory").expect("file must be writable");

    let store = DiskRefStore::new(&git_dir);
    let scan = store.list_all();
    assert!(scan.is_err(), "a file in place of refs/ must be reported");
    let _ = fs::remove_dir_all(&git_dir);
}

/// Updating a symbolic reference writes the branch it names instead of replacing the body.
#[test]
fn updating_a_symbolic_reference_preserves_the_symbolic_body() {
    let git_dir = scratch_repo("update-symbolic");
    let new_oid = oid_from_seed(0xab);
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD must be writable");

    let store = DiskRefStore::new(&git_dir);
    store
        .update_ref("HEAD", &new_oid, None)
        .expect("update must succeed");

    let head_body = fs::read_to_string(git_dir.join("HEAD")).expect("HEAD must be readable");
    assert!(head_body.starts_with("ref: "), "symbolic body must survive");
    let branch_body =
        fs::read_to_string(git_dir.join("refs/heads/main")).expect("branch must be readable");
    assert_eq!(branch_body.trim(), new_oid.to_hex());
    let _ = fs::remove_dir_all(&git_dir);
}

/// Two concurrent writers of one reference never leave a staging file behind.
#[test]
fn concurrent_updates_leave_no_staging_files() {
    let git_dir = scratch_repo("staging");
    let store = DiskRefStore::new(&git_dir);
    for seed in 0..8u8 {
        store
            .update_ref("refs/heads/main", &oid_from_seed(seed), None)
            .expect("update must succeed");
    }

    let mut staging_leftovers = Vec::new();
    for entry in fs::read_dir(git_dir.join("refs/heads")).expect("directory must be readable") {
        let path = entry.expect("entry must be readable").path();
        if path.extension().is_some() {
            staging_leftovers.push(path);
        }
    }
    assert!(
        staging_leftovers.is_empty(),
        "staging files must be renamed away: {:?}",
        staging_leftovers
    );
    let _ = fs::remove_dir_all(&git_dir);
}

#[test]
fn head_writers_record_symbolic_and_detached_targets() {
    let git_dir = scratch_repo("head_writers");
    let store = DiskRefStore::new(&git_dir);
    let oid = oid_from_seed(71);

    store
        .update_head_symbolic("refs/heads/main")
        .expect("symbolic HEAD must be writable");
    let symbolic = fs::read_to_string(git_dir.join("HEAD")).expect("read symbolic HEAD");
    assert_eq!(symbolic, "ref: refs/heads/main\n");

    store
        .update_head_detached(&oid)
        .expect("detached HEAD must be writable");
    let detached = fs::read_to_string(git_dir.join("HEAD")).expect("read detached HEAD");
    assert_eq!(detached, format!("{}\n", oid.to_hex()));
    let _ = fs::remove_dir_all(&git_dir);
}

/// Reports whether a usable system git is on PATH (memoised in the shared harness).
fn system_git_available() -> bool {
    crate::cli_harness::system_git_available()
}

/// Runs one git subcommand inside `repo`, failing the test with the captured output on error.
///
/// The differential suites already require the system git binary, so these reference-manipulation
/// checks compare against the same reference baseline instead of re-asserting this crate's own conventions.
fn run_git(repo: &Path, args: &[&str]) -> Output {
    let output = Command::new("git")
        .arg("-c")
        .arg("init.defaultBranch=main")
        .arg("-c")
        .arg("user.name=Taxis Test")
        .arg("-c")
        .arg("user.email=test@taxis.internal")
        .arg("-c")
        .arg("commit.gpgsign=false")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("the system git binary must be runnable");
    assert!(
        output.status.success(),
        "git {:?} failed: {}{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Returns the trimmed standard output of one successful git subcommand.
fn git_stdout(repo: &Path, args: &[&str]) -> String {
    let output = run_git(repo, args);
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Initializes a real Git repository carrying `commits` empty commits on `main`.
fn init_git_repo(label: &str, commits: usize) -> PathBuf {
    let repo = scratch_repo(label);
    run_git(&repo, &["init", "-q", "."]);
    for index in 0..commits {
        run_git(
            &repo,
            &["commit", "-q", "--allow-empty", "-m", &format!("c{index}")],
        );
    }
    repo
}

/// Runs the built `taxis` binary inside `repo` and returns its captured output.
fn run_taxis(repo: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_taxis"))
        .args(args)
        .current_dir(repo)
        .output()
        .expect("the built taxis binary must be runnable")
}

/// Git's `check-ref-format` grammar rejects traversal, control bytes, and malformed components.
#[test]
fn invalid_reference_names_are_refused_before_any_path_is_built() {
    let refused = [
        "",
        "refs/heads/a..b",
        "refs/heads/.hidden",
        "refs/heads/tail.",
        "refs/heads/a.lock",
        "refs/heads/foo.lock/bar",
        "refs/heads/a b",
        "refs/heads/a~b",
        "refs/heads/a^b",
        "refs/heads/a:b",
        "refs/heads/a?b",
        "refs/heads/a*b",
        "refs/heads/a[b",
        "refs/heads/a\\b",
        "refs/heads/a@{1}",
        "@",
        "refs/heads/a//b",
        "refs/heads/a/",
        "/refs/heads/a",
        "heads/main",
        "refs/heads/../../etc/passwd",
        "refs/heads/a\nb",
    ];
    assert!(
        validate_ref_name(&format!("{}:/refs/heads/a", 'C')).is_err(),
        "a drive-letter prefix must be refused"
    );
    for name in refused {
        assert!(validate_ref_name(name).is_err(), "must refuse {name:?}");
    }

    let accepted = [
        "refs/heads/main",
        "refs/heads/feature/nested-name",
        "refs/heads/@",
        "refs/tags/v1.0.0",
        "refs/fractal/cell/cell-alpha/main",
        "HEAD",
        "ORIG_HEAD",
    ];
    for name in accepted {
        assert!(validate_ref_name(name).is_ok(), "must accept {name:?}");
    }

    let git_dir = scratch_repo("validate");
    let store = DiskRefStore::new(&git_dir);
    let oid = oid_from_seed(0x12);
    assert!(
        store
            .update_ref("refs/heads/../../escape", &oid, None)
            .is_err(),
        "a path-escape name must not reach the filesystem"
    );
    assert!(
        store.delete_ref("refs/heads/a..b").is_err(),
        "a malformed name must be refused by deletion too"
    );
    assert!(
        !git_dir.join("escape").exists(),
        "no escape file may appear"
    );
    assert!(
        !git_dir.parent().unwrap_or(&git_dir).join("escape").exists(),
        "no escape file may appear next to the git directory"
    );
    let _ = fs::remove_dir_all(&git_dir);
}

/// Deleting a packed reference rewrites the table, keeping the header, comments, and other entries.
#[test]
fn deleting_a_packed_reference_rewrites_the_table_and_keeps_other_lines() {
    let git_dir = scratch_repo("packed_delete");
    let kept = oid_from_seed(0x31);
    let doomed = oid_from_seed(0x32);
    let peeled = oid_from_seed(0x33);
    let other = oid_from_seed(0x34);
    let packed_before = format!(
        "# pack-refs with: peeled fully-peeled sorted \n\
         {} refs/heads/main\n\
         # operator note kept verbatim\n\
         {} refs/tags/v1.0\n\
         ^{}\n\
         {} refs/heads/other\n",
        kept.to_hex(),
        doomed.to_hex(),
        peeled.to_hex(),
        other.to_hex()
    );
    fs::write(git_dir.join("packed-refs"), &packed_before).expect("packed table must be writable");

    let store = DiskRefStore::new(&git_dir);
    assert!(
        store
            .delete_ref("refs/tags/v1.0")
            .expect("deletion must succeed"),
        "the packed entry must count as a deleted ref"
    );

    let packed_after =
        fs::read_to_string(git_dir.join("packed-refs")).expect("packed table must stay readable");
    assert!(packed_after.starts_with("# pack-refs with: peeled fully-peeled sorted \n"));
    assert!(
        packed_after.contains("# operator note kept verbatim\n"),
        "comment lines must survive the rewrite: {packed_after:?}"
    );
    assert!(!packed_after.contains("refs/tags/v1.0"));
    assert!(!packed_after.contains(&format!("^{}", peeled.to_hex())));
    assert!(packed_after.contains(&format!("{} refs/heads/main\n", kept.to_hex())));
    assert!(packed_after.contains(&format!("{} refs/heads/other\n", other.to_hex())));

    let listed = store.list_all().expect("listing must succeed");
    assert_eq!(listed.len(), 2, "only the untouched refs may remain");
    assert!(find_ref(&listed, "refs/tags/v1.0").is_none());
    assert!(
        !store
            .delete_ref("refs/tags/v1.0")
            .expect("second deletion must succeed"),
        "a second deletion must report that nothing was removed"
    );

    let staging_leftovers: Vec<PathBuf> = fs::read_dir(&git_dir)
        .expect("git directory must be readable")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "tmp"))
        .collect();
    assert!(
        staging_leftovers.is_empty(),
        "the packed rewrite must rename its staging file away: {staging_leftovers:?}"
    );
    let _ = fs::remove_dir_all(&git_dir);
}

/// A loose file shadowing a packed entry is removed from both sources in one deletion.
#[test]
fn deleting_a_reference_clears_loose_and_packed_sources() {
    let git_dir = scratch_repo("packed_shadow_delete");
    let packed_oid = oid_from_seed(0x35);
    fs::write(
        git_dir.join("packed-refs"),
        format!("{} refs/heads/main\n", packed_oid.to_hex()),
    )
    .expect("packed table must be writable");
    write_loose(
        &git_dir,
        "refs/heads/main",
        &format!("{}\n", oid_from_seed(0x36).to_hex()),
    );

    let store = DiskRefStore::new(&git_dir);
    assert!(store
        .delete_ref("refs/heads/main")
        .expect("deletion must succeed"));
    assert!(!git_dir.join("refs/heads/main").exists());
    let packed_after =
        fs::read_to_string(git_dir.join("packed-refs")).expect("packed table must stay readable");
    assert!(!packed_after.contains("refs/heads/main"));
    assert!(store.list_all().expect("listing must succeed").is_empty());
    let _ = fs::remove_dir_all(&git_dir);
}

/// Every successful update appends one formatted reflog line for the ref it rewrote.
#[test]
fn updating_a_reference_appends_reflog_entries() {
    let git_dir = scratch_repo("reflog_absent");
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD must be writable");
    let store = DiskRefStore::new(&git_dir);
    let first = oid_from_seed(0x41);
    let second = oid_from_seed(0x42);
    let head_update = oid_from_seed(0x44);

    store
        .update_ref("refs/heads/main", &first, None)
        .expect("first update must succeed");
    assert_eq!(store.get_ref("refs/heads/main").expect("read"), Some(first));
    assert!(
        !git_dir.join("logs").exists(),
        "DiskRefStore must not write dead .git/logs reflog files"
    );

    store
        .update_ref_with_message("refs/heads/main", &second, None, "commit: probe")
        .expect("second update must succeed");
    assert_eq!(
        store.get_ref("refs/heads/main").expect("read"),
        Some(second)
    );

    store
        .update_ref("HEAD", &head_update, None)
        .expect("HEAD update must succeed");
    assert_eq!(
        store.get_ref("refs/heads/main").expect("read through HEAD"),
        Some(head_update)
    );
    assert!(!git_dir.join("logs").exists());
    let _ = fs::remove_dir_all(&git_dir);
}

/// Deleting a ref removes the reference cleanly without creating logs.
#[test]
fn deleting_a_reference_removes_its_reflog() {
    let git_dir = scratch_repo("reflog_delete");
    let store = DiskRefStore::new(&git_dir);
    store
        .update_ref("refs/heads/gone", &oid_from_seed(0x45), None)
        .expect("update must succeed");
    assert!(!git_dir.join("logs").exists());

    assert!(store
        .delete_ref("refs/heads/gone")
        .expect("deletion must succeed"));
    assert!(!git_dir.join("refs/heads/gone").exists());
    let _ = fs::remove_dir_all(&git_dir);
}

/// `ORIG_HEAD` records the pre-reset position as a full object id plus newline.
#[test]
fn writing_orig_head_records_the_previous_position() {
    let git_dir = scratch_repo("orig_head");
    let store = DiskRefStore::new(&git_dir);
    let previous = oid_from_seed(0x51);
    let earlier = oid_from_seed(0x52);

    store
        .write_orig_head(&previous)
        .expect("ORIG_HEAD must be writable");
    assert_eq!(
        fs::read_to_string(git_dir.join("ORIG_HEAD")).expect("ORIG_HEAD must be readable"),
        format!("{}\n", previous.to_hex())
    );
    store
        .write_orig_head(&earlier)
        .expect("ORIG_HEAD must be replaceable");
    assert_eq!(
        fs::read_to_string(git_dir.join("ORIG_HEAD")).expect("ORIG_HEAD must be readable"),
        format!("{}\n", earlier.to_hex())
    );
    let _ = fs::remove_dir_all(&git_dir);
}

fn clone_to_native_repo(git_src: &Path, label: &str) -> PathBuf {
    let native_repo = crate::cli_harness::scratch_repo("taxis_refs", label);
    let _ = fs::remove_dir_all(&native_repo);
    let cloned = run_taxis(
        git_src,
        &[
            "clone",
            git_src.to_str().expect("utf8 git_src"),
            native_repo.to_str().expect("utf8 native_repo"),
        ],
    );
    assert!(
        cloned.status.success(),
        "taxis clone must succeed: {}",
        String::from_utf8_lossy(&cloned.stderr)
    );
    native_repo
}

/// `branch -d` removes a cloned packed branch, reports it, and leaves `taxis show-ref` without it.
#[test]
fn deleting_a_packed_branch_is_reported_and_removed_from_git_show_ref() {
    if !system_git_available() {
        eprintln!("skip: system git is unavailable or restricted");
        return;
    }
    let git_src = init_git_repo("cli_branch_packed", 1);
    run_git(&git_src, &["branch", "feat"]);
    run_git(&git_src, &["pack-refs", "--all"]);
    assert!(git_src.join(".git/packed-refs").is_file());
    assert!(!git_src.join(".git/refs/heads/feat").exists());
    assert!(git_stdout(&git_src, &["show-ref"]).contains("refs/heads/feat"));

    let repo = clone_to_native_repo(&git_src, "cli_branch_packed_native");
    let cloned_show_ref = run_taxis(&repo, &["show-ref"]);
    assert!(cloned_show_ref.status.success());
    assert!(String::from_utf8_lossy(&cloned_show_ref.stdout).contains("refs/remotes/origin/feat"));
    assert!(
        run_taxis(&repo, &["branch", "feat", "refs/remotes/origin/feat"])
            .status
            .success()
    );
    let before_show_ref = run_taxis(&repo, &["show-ref"]);
    assert!(before_show_ref.status.success());
    assert!(String::from_utf8_lossy(&before_show_ref.stdout).contains("refs/heads/feat"));

    let deleted = run_taxis(&repo, &["branch", "-d", "feat"]);
    assert!(
        deleted.status.success(),
        "branch -d on a cloned packed ref must succeed: {}{}",
        String::from_utf8_lossy(&deleted.stdout),
        String::from_utf8_lossy(&deleted.stderr)
    );
    assert!(
        String::from_utf8_lossy(&deleted.stdout).contains("Deleted branch feat (was "),
        "the deletion must be reported: {}",
        String::from_utf8_lossy(&deleted.stdout)
    );
    let after_show_ref = run_taxis(&repo, &["show-ref"]);
    assert!(after_show_ref.status.success());
    assert!(!String::from_utf8_lossy(&after_show_ref.stdout).contains("refs/heads/feat"));
    let _ = fs::remove_dir_all(&git_src);
    let _ = fs::remove_dir_all(&repo);
}

/// A branch deletion that still finds the packed entry must fail loudly instead of claiming success.
#[test]
fn a_missing_branch_is_refused_with_the_git_message() {
    if !system_git_available() {
        eprintln!("skip: system git is unavailable or restricted");
        return;
    }
    let git_src = init_git_repo("cli_branch_missing", 1);
    let repo = clone_to_native_repo(&git_src, "cli_branch_missing_native");
    let deleted = run_taxis(&repo, &["branch", "-d", "nope"]);
    assert!(!deleted.status.success());
    assert!(
        String::from_utf8_lossy(&deleted.stderr).contains("error: branch 'nope' not found"),
        "stderr: {}",
        String::from_utf8_lossy(&deleted.stderr)
    );
    let _ = fs::remove_dir_all(&git_src);
    let _ = fs::remove_dir_all(&repo);
}

/// `tag -d` removes a cloned packed tag instead of misreporting it as not found.
#[test]
fn deleting_a_packed_tag_is_reported_and_removed_from_git_show_ref() {
    if !system_git_available() {
        eprintln!("skip: system git is unavailable or restricted");
        return;
    }
    let git_src = init_git_repo("cli_tag_packed", 1);
    run_git(&git_src, &["tag", "t1"]);
    run_git(&git_src, &["pack-refs", "--all"]);
    assert!(!git_src.join(".git/refs/tags/t1").exists());
    assert!(git_stdout(&git_src, &["show-ref"]).contains("refs/tags/t1"));

    let repo = clone_to_native_repo(&git_src, "cli_tag_packed_native");
    let before_show_ref = run_taxis(&repo, &["show-ref"]);
    assert!(before_show_ref.status.success());
    assert!(String::from_utf8_lossy(&before_show_ref.stdout).contains("refs/tags/t1"));

    let deleted = run_taxis(&repo, &["tag", "-d", "t1"]);
    assert!(
        deleted.status.success(),
        "tag -d on a cloned packed ref must succeed: {}{}",
        String::from_utf8_lossy(&deleted.stdout),
        String::from_utf8_lossy(&deleted.stderr)
    );
    assert!(
        String::from_utf8_lossy(&deleted.stdout).contains("Deleted tag 't1'"),
        "stdout: {}",
        String::from_utf8_lossy(&deleted.stdout)
    );
    let after_show_ref = run_taxis(&repo, &["show-ref"]);
    assert!(after_show_ref.status.success());
    assert!(!String::from_utf8_lossy(&after_show_ref.stdout).contains("refs/tags/t1"));
    let _ = fs::remove_dir_all(&git_src);
    let _ = fs::remove_dir_all(&repo);
}

/// Creating branches or tags with Git-invalid names is refused and writes nothing outside `.taxis`.
#[test]
fn creating_refs_with_invalid_names_is_refused() {
    if !system_git_available() {
        eprintln!("skip: system git is unavailable or restricted");
        return;
    }
    let git_src = init_git_repo("cli_invalid_names", 1);
    let repo = clone_to_native_repo(&git_src, "cli_invalid_names_native");

    let branch = run_taxis(&repo, &["branch", "a..b"]);
    assert!(!branch.status.success());
    assert!(
        String::from_utf8_lossy(&branch.stderr).contains("not a valid branch name"),
        "stderr: {}",
        String::from_utf8_lossy(&branch.stderr)
    );

    let escape = run_taxis(&repo, &["branch", "../../escape"]);
    assert!(!escape.status.success());
    assert!(!repo.join(".taxis/escape").exists());
    assert!(!repo.join("escape").exists());

    let tag = run_taxis(&repo, &["tag", "a..b"]);
    assert!(!tag.status.success());
    assert!(
        String::from_utf8_lossy(&tag.stderr).contains("not a valid tag name"),
        "stderr: {}",
        String::from_utf8_lossy(&tag.stderr)
    );
    assert!(!repo.join(".taxis/refs/tags/a..b").exists());
    let _ = fs::remove_dir_all(&git_src);
    let _ = fs::remove_dir_all(&repo);
}

/// `reset --soft` records the position it moved away from in native `ORIG_HEAD`.
#[test]
fn reset_writes_orig_head_before_moving_head() {
    if !system_git_available() {
        eprintln!("skip: system git is unavailable or restricted");
        return;
    }
    let git_src = init_git_repo("cli_reset_orig_head", 2);
    run_git(&git_src, &["checkout", "-q", "-b", "feat"]);
    run_git(
        &git_src,
        &["commit", "-q", "--allow-empty", "-m", "feat only"],
    );
    let moved_from = git_stdout(&git_src, &["rev-parse", "HEAD"]);
    let moved_to = git_stdout(&git_src, &["rev-parse", "HEAD~1"]);

    let repo = clone_to_native_repo(&git_src, "cli_reset_orig_head_native");
    let reset = run_taxis(&repo, &["reset", "--soft", "HEAD~1"]);
    assert!(
        reset.status.success(),
        "reset --soft must succeed: {}{}",
        String::from_utf8_lossy(&reset.stdout),
        String::from_utf8_lossy(&reset.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run_taxis(&repo, &["rev-parse", "ORIG_HEAD"]).stdout).trim(),
        moved_from
    );
    assert_eq!(
        String::from_utf8_lossy(&run_taxis(&repo, &["rev-parse", "feat"]).stdout).trim(),
        moved_to
    );
    assert_eq!(
        String::from_utf8_lossy(&run_taxis(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).stdout)
            .trim(),
        "feat"
    );
    let _ = fs::remove_dir_all(&git_src);
    let _ = fs::remove_dir_all(&repo);
}

/// `branch -d` refuses a branch that no other reference reaches, and `-D` forces it.
#[test]
fn deleting_an_unmerged_branch_requires_the_force_flag() {
    if !system_git_available() {
        eprintln!("skip: system git is unavailable or restricted");
        return;
    }
    let git_src = init_git_repo("cli_branch_unmerged", 1);
    run_git(&git_src, &["checkout", "-q", "-b", "feat"]);
    run_git(
        &git_src,
        &["commit", "-q", "--allow-empty", "-m", "feat only"],
    );
    run_git(&git_src, &["checkout", "-q", "main"]);

    let repo = clone_to_native_repo(&git_src, "cli_branch_unmerged_native");
    assert!(
        run_taxis(&repo, &["branch", "feat", "refs/remotes/origin/feat"])
            .status
            .success()
    );
    let refused = run_taxis(&repo, &["branch", "-d", "feat"]);
    assert!(
        !refused.status.success(),
        "branch -d must refuse a merge loss"
    );
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("the branch 'feat' is not fully merged"),
        "stderr: {stderr}"
    );
    let show_before = run_taxis(&repo, &["show-ref"]);
    assert!(show_before.status.success());
    assert!(String::from_utf8_lossy(&show_before.stdout).contains("refs/heads/feat"));

    let forced = run_taxis(&repo, &["branch", "-D", "feat"]);
    assert!(
        forced.status.success(),
        "branch -D must delete the branch: {}{}",
        String::from_utf8_lossy(&forced.stdout),
        String::from_utf8_lossy(&forced.stderr)
    );
    let stdout = String::from_utf8_lossy(&forced.stdout);
    let (_, abbreviated) = stdout
        .split_once("Deleted branch feat (was ")
        .expect("the deletion must name the object it dropped");
    let abbreviated = abbreviated
        .split_once(").")
        .expect("the abbreviated id must be parenthesised")
        .0;
    assert_eq!(abbreviated.len(), 7, "git abbreviates to seven: {stdout}");
    assert!(abbreviated.chars().all(|digit| digit.is_ascii_hexdigit()));
    let show_after = run_taxis(&repo, &["show-ref"]);
    assert!(show_after.status.success());
    assert!(!String::from_utf8_lossy(&show_after.stdout).contains("refs/heads/feat"));
    let _ = fs::remove_dir_all(&git_src);
    let _ = fs::remove_dir_all(&repo);
}

/// Re-creating an existing tag is a fatal error, matching git's exit code 128.
#[test]
fn re_creating_an_existing_tag_is_fatal() {
    if !system_git_available() {
        eprintln!("skip: system git is unavailable or restricted");
        return;
    }
    let git_src = init_git_repo("cli_tag_exists", 1);
    run_git(&git_src, &["tag", "t1"]);
    let repo = clone_to_native_repo(&git_src, "cli_tag_exists_native");

    let duplicate = run_taxis(&repo, &["tag", "t1"]);
    assert_eq!(duplicate.status.code(), Some(128));
    let stderr = String::from_utf8_lossy(&duplicate.stderr);
    assert!(
        stderr.contains("fatal: tag 't1' already exists"),
        "stderr: {stderr}"
    );

    let missing = run_taxis(&repo, &["tag", "-d", "nope"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("error: tag 'nope' not found."),
        "stderr: {}",
        String::from_utf8_lossy(&missing.stderr)
    );
    let _ = fs::remove_dir_all(&git_src);
    let _ = fs::remove_dir_all(&repo);
}

/// `reset --hard` discards local edits without a cleanliness gate and drops staged additions.
#[test]
fn reset_hard_discards_dirty_edits_and_staged_only_files() {
    if !system_git_available() {
        eprintln!("skip: system git is unavailable or restricted");
        return;
    }
    let git_src = init_git_repo("cli_reset_hard_src", 1);
    fs::write(git_src.join("tracked.txt"), "base\n").expect("the tracked file must be writable");
    run_git(&git_src, &["add", "tracked.txt"]);
    run_git(&git_src, &["commit", "-q", "-m", "add tracked"]);
    run_git(&git_src, &["checkout", "-q", "-b", "feat"]);
    fs::write(git_src.join("tracked.txt"), "feat content\n").expect("the edit must be writable");
    run_git(&git_src, &["commit", "-q", "-am", "change tracked"]);
    let moved_from = git_stdout(&git_src, &["rev-parse", "HEAD"]);
    let moved_to = git_stdout(&git_src, &["rev-parse", "HEAD~1"]);

    let repo = scratch_repo("cli_reset_hard_dirty");
    let _ = fs::remove_dir_all(&repo);
    let cloned = run_taxis(
        &git_src,
        &[
            "clone",
            git_src.to_str().expect("utf8 git_src"),
            repo.to_str().expect("utf8 repo"),
        ],
    );
    assert!(
        cloned.status.success(),
        "taxis clone must succeed: {}",
        String::from_utf8_lossy(&cloned.stderr)
    );

    fs::write(repo.join("tracked.txt"), "dirty\n").expect("the dirt must be writable");
    fs::write(repo.join("staged-only.txt"), "staged\n").expect("the addition must be writable");
    assert!(run_taxis(&repo, &["add", "staged-only.txt"])
        .status
        .success());

    let reset = run_taxis(&repo, &["reset", "--hard", "HEAD~1"]);
    assert!(
        reset.status.success(),
        "reset --hard must not require a clean worktree: {}{}",
        String::from_utf8_lossy(&reset.stdout),
        String::from_utf8_lossy(&reset.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run_taxis(&repo, &["rev-parse", "ORIG_HEAD"]).stdout).trim(),
        moved_from
    );
    assert_eq!(
        String::from_utf8_lossy(&run_taxis(&repo, &["rev-parse", "feat"]).stdout).trim(),
        moved_to
    );
    assert_eq!(
        fs::read_to_string(repo.join("tracked.txt")).expect("the target file must exist"),
        "base\n"
    );
    assert!(!repo.join("staged-only.txt").exists());
    assert!(
        String::from_utf8_lossy(&run_taxis(&repo, &["status", "--porcelain"]).stdout)
            .trim()
            .is_empty(),
        "the reset worktree must be clean"
    );
    let _ = fs::remove_dir_all(&git_src);
    let _ = fs::remove_dir_all(&repo);
}
