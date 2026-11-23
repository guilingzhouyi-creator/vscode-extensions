//! Module: taxis_cmd::preflight — Single-Call Agent Preflight Inspector
//! File Path: src/bin/taxis_cmd/preflight.rs
//! Architecture Role: Combines scoped repository status, intent blackboard collision checks
//!   (optional atomic lease claim), quarantine alerts, verify receipt state, and recent commits
//!   into one deterministic JSON or concise human payload.
//! Dependencies & Triggers: Dispatched by `taxis preflight`.
//! Responsibilities: Eliminate multi-turn CLI round-trips before an Agent edits files.
//! Exit Semantics & Design Rationale: Exits non-zero on active blackboard collision when `--claim`
//!   fails or on unreadable repository state.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::time::{SystemTime, UNIX_EPOCH};

use fg_core::models::{path_matches_scope, SymbolClaim};
use fg_index::quarantine::{default_quarantine_dir, QuarantineRegistry, QuarantineStatus};
use fg_object::borrowed::GitCommitRef;
use fractal_git::constants::cli::CliTag;
use fractal_git::DiskBlackboardStore;
use serde::Serialize;

use super::common::{fail_fatal, fail_io, find_arg_value, print_json, reject, CliContext};
use super::repo_view::RepoView;
use super::status::{collect_status_with_untracked, StatusEntry};
use super::verify::VERIFY_RECEIPT_FILENAME;

#[derive(Serialize)]
struct PreflightCommitSummary {
    oid: String,
    subject: String,
}

#[derive(Serialize)]
struct PreflightStatusSummary {
    scope: String,
    total_changes: usize,
    staged: usize,
    unstaged: usize,
    untracked: usize,
    conflicted: usize,
    paths: Vec<String>,
}

fn current_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Dispatches `taxis preflight [--scope <glob>] [--card <id>] [--claim] [--ttl <sec>] [--json]`.
pub fn handle_preflight(ctx: &CliContext) {
    let view = match RepoView::open(ctx) {
        Ok(opened) => opened,
        Err(open_err) => fail_fatal(open_err),
    };
    let scope = find_arg_value(&ctx.args, &["--scope"]).unwrap_or("*");
    let limit = find_arg_value(&ctx.args, &["--limit"])
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 20);
    let do_claim = ctx.args.iter().any(|a| a == "--claim");
    let entries = match collect_status_with_untracked(&view, true) {
        Ok(collected) => collected,
        Err(status_err) => fail_fatal(status_err),
    };
    let status_summary = build_status_summary(&entries, scope);
    let head_label = resolve_head_label(&view);
    let (claimed_lease, blackboard_conflicts, active_leases) =
        inspect_or_claim_blackboard(ctx, scope, do_claim);
    let quarantine_isolated = collect_isolated_quarantine(&ctx.git_dir);
    let verify_receipt = read_verify_receipt_summary(&ctx.git_dir);
    let recent_commits = collect_recent_commits(&view, limit);

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": "preflight",
            "head": head_label,
            "status": status_summary,
            "blackboard": {
                "claimed": claimed_lease,
                "active_leases": active_leases,
                "collisions": blackboard_conflicts,
            },
            "quarantine_isolated": quarantine_isolated,
            "verify_receipt": verify_receipt,
            "recent_commits": recent_commits,
        }));
        return;
    }

    println!(
        "preflight: head={head_label} scope={scope} changes={} active_leases={} quarantine={} commits={}",
        status_summary.total_changes,
        active_leases,
        quarantine_isolated.len(),
        recent_commits.len()
    );
}

fn resolve_head_label(view: &RepoView) -> String {
    if let Ok(Some((branch, oid_opt))) = view.head_branch() {
        return match oid_opt {
            Some(oid) => format!("{branch} ({})", &oid.to_hex()[..8]),
            None => format!("{branch} (unborn)"),
        };
    }
    view.effective_head_commit().ok().flatten().map_or_else(
        || "unborn".to_owned(),
        |(r, oid)| format!("{r} ({})", &oid.to_hex()[..8]),
    )
}

fn build_status_summary(entries: &[StatusEntry], scope: &str) -> PreflightStatusSummary {
    let scoped: Vec<&StatusEntry> = entries
        .iter()
        .filter(|e| scope == "*" || path_matches_scope(&e.path, scope))
        .collect();
    PreflightStatusSummary {
        scope: scope.to_owned(),
        total_changes: scoped.len(),
        staged: scoped.iter().filter(|e| e.is_staged()).count(),
        unstaged: scoped.iter().filter(|e| e.is_unstaged()).count(),
        untracked: scoped.iter().filter(|e| e.is_untracked()).count(),
        conflicted: scoped.iter().filter(|e| e.is_conflicted()).count(),
        paths: scoped.iter().take(50).map(|e| e.path.clone()).collect(),
    }
}

fn inspect_or_claim_blackboard(
    ctx: &CliContext,
    scope: &str,
    do_claim: bool,
) -> (Option<serde_json::Value>, Vec<serde_json::Value>, usize) {
    let store = DiskBlackboardStore::new(&ctx.git_dir);
    let now_ms = current_now_ms();
    let all_boards = if do_claim {
        match store.load_all() {
            Ok(boards) => boards,
            Err(err) => reject(
                CliTag::VERIFY_FAIL,
                format!("Blackboard lease store error during preflight --claim: {err}"),
            ),
        }
    } else {
        store.load_all().unwrap_or_default()
    };
    let active_leases: usize = all_boards
        .iter()
        .map(|b| {
            b.active_leases
                .iter()
                .filter(|l| !l.is_expired(now_ms))
                .count()
        })
        .sum();
    let file_target = find_arg_value(&ctx.args, &["--file"]).unwrap_or(scope);
    let agent_id = find_arg_value(&ctx.args, &["--agent"]).unwrap_or("agent-preflight");

    let collisions: Vec<serde_json::Value> = all_boards
        .iter()
        .flat_map(|b| b.active_leases.iter())
        .filter(|l| {
            !l.is_expired(now_ms)
                && l.agent_uid != agent_id
                && (scope == "*"
                    || path_matches_scope(&l.file_path, scope)
                    || path_matches_scope(file_target, &l.file_path))
        })
        .filter_map(|l| serde_json::to_value(l).ok())
        .collect();

    if !do_claim {
        return (None, collisions, active_leases);
    }

    if !collisions.is_empty() {
        reject(
            CliTag::VERIFY_FAIL,
            format!(
                "preflight --claim blocked by {} active lease collision(s) across blackboards for '{}'",
                collisions.len(),
                file_target
            ),
        );
    }

    let floor = fg_gate::BranchGovernanceFloor::resolve(&ctx.git_dir);
    let coords =
        super::fractal_context::ActiveFractalCoordinates::resolve(&ctx.git_dir, &ctx.args, &floor)
            .unwrap_or_else(|err| reject(CliTag::VERIFY_FAIL, err));
    let card_id = coords
        .card_id
        .unwrap_or_else(|| fg_core::constants::policy::DEFAULT_CARD_ID.to_owned());
    let ttl_sec = find_arg_value(&ctx.args, &["--ttl"])
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(300);
    let claim = SymbolClaim::new(agent_id, file_target, scope, ttl_sec, now_ms);

    let outcome = store
        .update_card(&card_id, &coords.cell_id, |board| {
            let claim_outcome = board.claim_symbol(claim);
            Ok((claim_outcome.is_ok(), claim_outcome))
        })
        .unwrap_or_else(|err| fail_io("update blackboard during preflight", err));

    match outcome {
        Ok(lease) => (
            serde_json::to_value(lease).ok(),
            collisions,
            active_leases + 1,
        ),
        Err(collision) => reject(
            CliTag::VERIFY_FAIL,
            format!(
                "preflight lease conflict on '{}': held by '{}'",
                collision.file_path, collision.conflicting_agent
            ),
        ),
    }
}

fn collect_isolated_quarantine(git_dir: &std::path::Path) -> Vec<String> {
    let qdir = default_quarantine_dir(git_dir);
    let Ok(ledger) = QuarantineRegistry::load_from_dir(&qdir) else {
        return Vec::new();
    };
    ledger
        .records
        .into_iter()
        .filter(|r| r.status == QuarantineStatus::Isolated)
        .map(|r| r.quarantine_id)
        .collect()
}

fn read_verify_receipt_summary(git_dir: &std::path::Path) -> Option<serde_json::Value> {
    let candidate = git_dir.join(VERIFY_RECEIPT_FILENAME);
    let bytes = std::fs::read(candidate).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some(serde_json::json!({
        "all_gates_passed": val.get("all_gates_passed"),
        "mutation_trials": val.get("mutation_trials"),
        "receipt_digest": val.get("receipt_digest"),
    }))
}

fn collect_recent_commits(view: &RepoView, limit: usize) -> Vec<PreflightCommitSummary> {
    let Some((_, mut cursor)) = view.effective_head_commit().ok().flatten() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for _ in 0..limit {
        let Ok(obj) = view.object(&cursor) else {
            break;
        };
        let Ok(parsed) = GitCommitRef::parse(&obj.payload) else {
            break;
        };
        let subject = parsed.message().lines().next().unwrap_or("").trim();
        out.push(PreflightCommitSummary {
            oid: cursor.to_hex(),
            subject: subject.to_owned(),
        });
        let Some(parent) = parsed.parents().first().copied() else {
            break;
        };
        cursor = parent;
    }
    out
}
