//! Module: taxis_cmd::blackboard — SubAgent Intent Blackboard CLI Dispatcher
//! File Path: src/bin/taxis_cmd/blackboard.rs
//! Architecture Role: Dispatches cooperative intent lease operations (claim, check, release, list)
//!   for concurrent SubAgents sharing a parent Card worktree.
//! Dependencies & Triggers: Invoked when `taxis blackboard` or `taxis bb` is called.
//! Responsibilities: CLI argument parsing, collision detection, and JSON/human reporting.
//! Exit Semantics & Design Rationale:
//!   - Collision rejection terminates with non-zero exit code so agent scripts immediately halt.
//!   - Human and JSON modes provide dual-faced clarity.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::time::{SystemTime, UNIX_EPOCH};

use fg_core::models::SymbolClaim;
use fractal_git::constants::cli::CliTag;
use fractal_git::DiskBlackboardStore;

use super::common::{fail_io, find_arg_value, print_json, reject, CliContext};

/// Returns the current host time in milliseconds since UNIX epoch.
fn current_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Dispatches intent blackboard subcommands (claim, check, release, list).
pub fn handle_blackboard(ctx: &CliContext) {
    let action = ctx.args.first().map(|a| a.as_str()).unwrap_or("list");

    let floor = fg_gate::BranchGovernanceFloor::resolve(&ctx.git_dir);
    let coords = match super::fractal_context::ActiveFractalCoordinates::resolve(
        &ctx.git_dir,
        &ctx.args,
        &floor,
    ) {
        Ok(resolved) => resolved,
        Err(coord_err) => reject(CliTag::VERIFY_FAIL, coord_err),
    };
    let card_id_owned = coords
        .card_id
        .unwrap_or_else(|| fg_core::constants::policy::DEFAULT_CARD_ID.to_owned());
    let card_id = card_id_owned.as_str();
    let cell_id = coords.cell_id.as_str();
    let store = DiskBlackboardStore::new(&ctx.git_dir);
    let now_ms = current_now_ms();

    match action {
        "claim" => handle_claim(ctx, &store, card_id, cell_id, now_ms),
        "check" => handle_check(ctx, &store, card_id, cell_id, now_ms),
        "release" => handle_release(ctx, &store, card_id, cell_id, now_ms),
        "list" | "show" => handle_list(ctx, &store, card_id, cell_id, now_ms),
        other => reject(
            CliTag::ERROR,
            format!(
                "unknown blackboard action '{other}'. Valid actions: claim, check, release, list"
            ),
        ),
    }
}

fn handle_claim(
    ctx: &CliContext,
    store: &DiskBlackboardStore,
    card_id: &str,
    cell_id: &str,
    now_ms: i64,
) {
    let agent = match find_arg_value(&ctx.args, &["--agent"]) {
        Some(a) => a,
        None => reject(CliTag::ERROR, "missing required flag: --agent <agent_uid>"),
    };
    let file = match find_arg_value(&ctx.args, &["--file"]) {
        Some(f) => f,
        None => reject(CliTag::ERROR, "missing required flag: --file <path>"),
    };
    let scope = find_arg_value(&ctx.args, &["--scope"]).unwrap_or("*");
    let symbol = find_arg_value(&ctx.args, &["--symbol"]);
    let symbol_kind = find_arg_value(&ctx.args, &["--symbol-kind"]);
    let ttl_sec: u64 = find_arg_value(&ctx.args, &["--ttl"])
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);

    let mut claim = SymbolClaim::new(agent, file, scope, ttl_sec, now_ms);
    if let Some(name) = symbol {
        claim = claim.with_symbol(name, symbol_kind);
    }

    let claim_result = match store.update_card(card_id, cell_id, |board| {
        let outcome = board.claim_symbol(claim);
        let dirty = outcome.is_ok();
        Ok((dirty, outcome))
    }) {
        Ok(res_val) => res_val,
        Err(err) => fail_io("update blackboard", err),
    };

    match claim_result {
        Ok(lease) => {
            if ctx.json_mode {
                print_json(&serde_json::json!({
                    "status": "claimed",
                    "lease": lease,
                }));
            } else {
                println!(
                    "{} Lease '{}' claimed by agent '{}' for '{}' (scope: '{}', ttl: {}s)",
                    CliTag::VERIFY_PASS,
                    lease.lease_id,
                    lease.agent_uid,
                    lease.file_path,
                    lease.scope_id,
                    lease.ttl_seconds
                );
            }
        }
        Err(collision) => {
            if ctx.json_mode {
                print_json(&serde_json::json!({
                    "status": "conflict",
                    "collision": collision,
                }));
            }
            reject(
                CliTag::VERIFY_FAIL,
                format!(
                    "Intent conflict detected: scope '{}' in '{}' is already claimed by agent '{}' (lease: {}, remaining TTL: {}s)",
                    collision.scope_id,
                    collision.file_path,
                    collision.conflicting_agent,
                    collision.conflicting_lease_id,
                    collision.remaining_ttl_seconds
                ),
            );
        }
    }
}

fn handle_check(
    ctx: &CliContext,
    store: &DiskBlackboardStore,
    card_id: &str,
    cell_id: &str,
    now_ms: i64,
) {
    let file = match find_arg_value(&ctx.args, &["--file"]) {
        Some(f) => f,
        None => reject(CliTag::ERROR, "missing required flag: --file <path>"),
    };
    let scope = find_arg_value(&ctx.args, &["--scope"]).unwrap_or("*");
    let symbol = find_arg_value(&ctx.args, &["--symbol"]);

    let board = match store.load_or_create(card_id, cell_id) {
        Ok(b) => b,
        Err(err) => fail_io("load blackboard", err),
    };

    if let Some(collision) = board.check_collision_symbol(file, scope, symbol, now_ms) {
        if ctx.json_mode {
            print_json(&serde_json::json!({
                "status": "conflict",
                "collision": collision,
            }));
        }
        reject(
            CliTag::VERIFY_FAIL,
            format!(
                "Scope collision: '{}' in '{}' is claimed by agent '{}' (remaining TTL: {}s)",
                collision.scope_id,
                collision.file_path,
                collision.conflicting_agent,
                collision.remaining_ttl_seconds
            ),
        );
    } else {
        if ctx.json_mode {
            print_json(&serde_json::json!({
                "status": "clear",
                "file": file,
                "scope": scope,
            }));
        } else {
            println!(
                "{} Scope '{}' in '{}' is clear for modification.",
                CliTag::VERIFY_PASS,
                scope,
                file
            );
        }
    }
}

fn handle_release(
    ctx: &CliContext,
    store: &DiskBlackboardStore,
    card_id: &str,
    cell_id: &str,
    _now_ms: i64,
) {
    let maybe_lease = find_arg_value(&ctx.args, &["--lease"]);
    let maybe_agent = find_arg_value(&ctx.args, &["--agent"]);
    if maybe_lease.is_none() && maybe_agent.is_none() {
        reject(
            CliTag::ERROR,
            "must specify either --lease <id> or --agent <uid> to release",
        );
    }

    let force = ctx.args.iter().any(|a| a == "--force" || a == "-f");
    let has_authority = find_arg_value(&ctx.args, &["--token"]).is_some_and(|tok| {
        fg_gate::authority::verify_human_authority(&ctx.git_dir, Some(tok)).is_ok()
    });
    let allow_override = force || has_authority;
    let env_agent = std::env::var("TAXIS_AGENT_ID").ok();

    if let (None, Some(target_agent), Some(ref caller)) = (maybe_lease, maybe_agent, &env_agent) {
        if !allow_override && caller != target_agent {
            reject(
                CliTag::AUTHORITY_BREACH,
                format!(
                    "agent '{caller}' cannot release leases owned by '{target_agent}' without --force or human --token"
                ),
            );
        }
    }

    let caller_agent = maybe_agent.or(env_agent.as_deref());
    let released_count = match store.update_card(card_id, cell_id, |board| {
        let count = if let Some(lease_id) = maybe_lease {
            if let Some(target_lease) = board.active_leases.iter().find(|l| l.lease_id == lease_id) {
                if !allow_override && caller_agent != Some(target_lease.agent_uid.as_str()) {
                    return Err(fg_core::error::FractalError::PolicyViolation(format!(
                        "cannot release lease '{}' owned by '{}' without matching --agent/TAXIS_AGENT_ID or --force/--token",
                        lease_id, target_lease.agent_uid
                    )));
                }
            }
            usize::from(board.release(lease_id))
        } else if let Some(agent) = maybe_agent {
            board.release_agent(agent)
        } else {
            0
        };
        Ok((count > 0, count))
    }) {
        Ok(count) => count,
        Err(fg_core::error::FractalError::PolicyViolation(msg)) => {
            reject(CliTag::AUTHORITY_BREACH, msg);
        }
        Err(err) => fail_io("update blackboard", err),
    };

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "status": "released",
            "released_count": released_count,
        }));
    } else {
        println!(
            "{} Released {} intent lease(s).",
            CliTag::VERIFY_PASS,
            released_count
        );
    }
}

fn handle_list(
    ctx: &CliContext,
    store: &DiskBlackboardStore,
    card_id: &str,
    cell_id: &str,
    now_ms: i64,
) {
    let board = match store.update_card(card_id, cell_id, |board| {
        let pruned = board.prune_expired(now_ms);
        Ok((pruned > 0, board.clone()))
    }) {
        Ok(b) => b,
        Err(err) => fail_io("load blackboard", err),
    };

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "card_id": board.card_id,
            "cell_id": board.cell_id,
            "leases": board.active_leases,
        }));
    } else {
        println!(
            "=== Active Intent Blackboard: Card '{}' (Cell: '{}') ===",
            board.card_id, board.cell_id
        );
        if board.active_leases.is_empty() {
            println!("  (no active leases held)");
        } else {
            for lease in &board.active_leases {
                let remaining = lease.remaining_ttl_seconds(now_ms);
                println!(
                    "  - [{}] Agent: '{}' -> '{}' | scope: '{}' (remaining: {}s)",
                    lease.lease_id, lease.agent_uid, lease.file_path, lease.scope_id, remaining
                );
            }
        }
    }
}
