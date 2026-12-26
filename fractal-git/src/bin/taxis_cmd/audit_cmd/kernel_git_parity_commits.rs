//! Module: taxis_cmd::audit_cmd::kernel_git_parity_commits — Live Commit Differential Verifier
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_git_parity_commits.rs
//! Architecture Role: Verifies live differential Git commit OID parity across single-parent,
//!   merge, octopus-parent ordering, multiline/CRLF/UTF-8 messages, and timezone offsets.
//! Domain Governance Rules: FGT-OBJ-001, FGT-PRF-001.

use std::fmt::Write as _;
use std::path::Path;

use fg_core::models::{GitSignature, Oid};
use fg_object::GitCommit;

use super::{git_commit_tree, push_parity_violation};

/// Specification for one differential commit parity vector.
pub(super) struct CommitSpec<'a> {
    /// Human-readable diagnostic vector description.
    pub(super) label: &'a str,
    /// Root tree SHA-1 hex string referenced by this commit.
    pub(super) tree_hex: &'a str,
    /// Ordered parent commit SHA-1 hex strings.
    pub(super) parents: &'a [&'a str],
    /// Author identity and timestamp signature.
    pub(super) author: GitSignature,
    /// Committer identity and timestamp signature.
    pub(super) committer: GitSignature,
    /// Raw commit message body bytes as UTF-8 text.
    pub(super) message: &'a str,
}

/// Builds a deterministic `GitSignature` with an explicit timezone offset string.
pub(super) fn sig_with_tz(name: &str, tz_offset: &str, timestamp_sec: i64) -> GitSignature {
    GitSignature {
        name: name.to_owned(),
        email: "parity@example.com".to_owned(),
        timestamp_sec,
        tz_offset: tz_offset.to_owned(),
    }
}

/// Creates `count` deterministic parent commits for testing single-parent, merge, and octopus
/// parent ordering parity.
pub(super) fn bootstrap_parent_commits(
    git_bin: &str,
    git_dir: &Path,
    tree_hex: &str,
    count: usize,
    violations: &mut Vec<String>,
) -> Vec<String> {
    let mut parents = Vec::with_capacity(count);
    let mut msg = String::with_capacity(24);
    for idx in 0..count {
        let sig = sig_with_tz("Parity Parent", "+0000", 1_600_000_000 + idx as i64);
        msg.clear();
        let _ = writeln!(&mut msg, "parent {idx}");
        let spec = CommitSpec {
            label: "bootstrap parent",
            tree_hex,
            parents: &[],
            author: sig.clone(),
            committer: sig,
            message: &msg,
        };
        if let Some(oid) = check_single_commit(git_bin, git_dir, &spec, violations) {
            parents.push(oid);
        }
    }
    parents
}

/// Verifies 13 commit vectors across parent counts, multiline/CRLF/UTF-8 messages, and timezones.
pub(super) fn diff_commit_vectors(
    git_bin: &str,
    git_dir: &Path,
    tree_hex: &str,
    parents: &[String],
    violations: &mut Vec<String>,
) -> usize {
    let author = sig_with_tz("Parity Author", "+0800", 1_700_000_000);
    let committer = sig_with_tz("Parity Committer", "+0800", 1_700_000_000);

    let one_parent = [parents[0].as_str()];
    let two_parents = [parents[0].as_str(), parents[1].as_str()];
    let three_parents = [
        parents[0].as_str(),
        parents[1].as_str(),
        parents[2].as_str(),
    ];

    let parent_cases: [(&str, &[&str], &str); 4] = [
        ("root commit without parents", &[], "initial commit\n"),
        (
            "single parent merge-free commit",
            &one_parent,
            "second commit\n",
        ),
        (
            "two parent merge commit",
            &two_parents,
            "Merge branch 'feature/x'\n",
        ),
        ("three parent octopus commit", &three_parents, "octopus\n"),
    ];
    let message_cases: [(&str, &str); 6] = [
        ("message without trailing newline", "no newline at end"),
        (
            "multi line message",
            "subject line\n\nbody paragraph one\nbody paragraph two\n",
        ),
        (
            "leading blank line in message",
            "\nmessage after blank line\n",
        ),
        ("non ascii message", "阶段交付完成 🚀\n"),
        ("tab inside message", "col1\tcol2\n"),
        ("carriage return inside message", "line one\r\nline two\n"),
    ];

    let mut count = 0usize;
    for (label, case_parents, message) in parent_cases {
        count += 1;
        let spec = CommitSpec {
            label,
            tree_hex,
            parents: case_parents,
            author: author.clone(),
            committer: committer.clone(),
            message,
        };
        let _ = check_single_commit(git_bin, git_dir, &spec, violations);
    }
    for (label, message) in message_cases {
        count += 1;
        let spec = CommitSpec {
            label,
            tree_hex,
            parents: &[],
            author: author.clone(),
            committer: committer.clone(),
            message,
        };
        let _ = check_single_commit(git_bin, git_dir, &spec, violations);
    }

    let zoned_messages = ["zone variant 0\n", "zone variant 1\n", "zone variant 2\n"];
    let timezones = ["-0500", "+0000", "+0530"];
    for (idx, tz) in timezones.iter().enumerate() {
        count += 1;
        let spec = CommitSpec {
            label: "timezone commit",
            tree_hex,
            parents: &[],
            author: sig_with_tz("Parity Author", tz, 1_700_000_000 + idx as i64),
            committer: sig_with_tz("Parity Committer", tz, 1_700_000_000 + idx as i64),
            message: zoned_messages[idx],
        };
        let _ = check_single_commit(git_bin, git_dir, &spec, violations);
    }

    count
}

/// Encodes one commit via `fg_object::GitCommit` and compares its OID with `git commit-tree`.
fn check_single_commit(
    git_bin: &str,
    git_dir: &Path,
    spec: &CommitSpec<'_>,
    violations: &mut Vec<String>,
) -> Option<String> {
    let Ok(tree_oid) = Oid::from_hex(spec.tree_hex) else {
        violations.push(format!("FGT-OBJ-001 invalid tree oid in {}", spec.label));
        return None;
    };
    let mut parent_oids = Vec::with_capacity(spec.parents.len());
    let mut err_scratch = String::with_capacity(96);
    for parent_hex in spec.parents {
        match Oid::from_hex(parent_hex) {
            Ok(oid) => parent_oids.push(oid),
            Err(err) => {
                push_parity_violation(
                    violations,
                    &mut err_scratch,
                    format_args!("FGT-OBJ-001 invalid parent oid in {}: {err}", spec.label),
                );
                return None;
            }
        }
    }

    let commit = GitCommit::new(
        tree_oid,
        parent_oids,
        spec.author.clone(),
        spec.committer.clone(),
        spec.message,
        None,
    );
    let engine_oid = commit.oid_hex();
    match git_commit_tree(git_bin, git_dir, spec) {
        Ok(git_oid) => {
            if engine_oid != git_oid {
                violations.push(format!(
                    "FGT-OBJ-001 commit parity failure on {}: git {git_oid}, engine {engine_oid}",
                    spec.label
                ));
            }
            Some(git_oid)
        }
        Err(err) => {
            violations.push(format!(
                "FGT-OBJ-001 git commit-tree failed on {}: {err}",
                spec.label
            ));
            None
        }
    }
}
