//! Module: taxis_cmd::verify_exec — Transactional Build/Test Verification Executor
//! File Path: src/bin/taxis_cmd/verify_exec.rs
//! Architecture Role: Runs an explicit verification command (`taxis verify --exec "<cmd>"`)
//!   inside the workspace, issues a signed SM3 measured verification receipt on exit 0, and
//!   supports `--quarantine-on-fail` or `--rollback-on-fail` recovery on failure.
//! Dependencies & Triggers: Dispatched from `verify::handle_verify` when `--exec` is supplied.
//! Responsibilities: Process isolation with file-backed output capture, timeout guard, measured
//!   receipt emission, and non-zero quarantine cleanup.
//! Exit Semantics & Design Rationale: Exits 0 iff the command completes within timeout and
//!   exits 0; fails closed otherwise.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::time::Duration;

use fg_core::models::{
    current_unix_seconds, AuditIkceVerdict, AuditRecord, AuditScore, AuditTkcvVerdict,
    UnsignedAuditRecordParams,
};
use fg_gate::authority::verify_human_authority;
use fractal_git::constants::cli::CliTag;

use super::common::{find_arg_value, print_json, reject, CliContext};
use super::repo_view::RepoView;
use super::verify::compute_sm3_hex;
use super::verify_exec_isolate::{quarantine_dirty_workspace, try_rollback_tracked_dirty};
use super::verify_exec_runner::{run_shell_command_with_logs, write_measured_receipt};

/// Runs `taxis verify --exec "<cmd>" [--timeout <sec>] [--quarantine-on-fail | --rollback-on-fail]`.
pub(crate) fn handle_verify_exec(ctx: &CliContext) {
    let cmd_str = find_arg_value(&ctx.args, &["--exec"])
        .or_else(|| inline_exec_arg(&ctx.args))
        .unwrap_or_else(|| reject(CliTag::ERROR, "verify --exec requires a command string"));
    let timeout_secs = find_arg_value(&ctx.args, &["--timeout"])
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(300)
        .clamp(1, 3600);
    let quarantine_on_fail = ctx.args.iter().any(|a| a == "--quarantine-on-fail");
    let rollback_on_fail = ctx.args.iter().any(|a| a == "--rollback-on-fail");

    let secret = verify_human_authority(&ctx.git_dir, find_arg_value(&ctx.args, &["--token"]))
        .unwrap_or_else(|err| {
            reject(
                CliTag::AUTHORITY_BREACH,
                format!("taxis verify --exec requires verified human authority: {err}"),
            )
        });
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let exec_res =
        run_shell_command_with_logs(&work_root, cmd_str, Duration::from_secs(timeout_secs));

    if !exec_res.timed_out && exec_res.exit_code == 0 {
        let rev_hex = resolve_short_rev(ctx);
        let now_t = u64::try_from(current_unix_seconds()).unwrap_or(0);
        let mut record = AuditRecord::new_unsigned(UnsignedAuditRecordParams {
            t: now_t,
            clk: 1,
            rev: rev_hex,
            prev: "00000000".to_owned(),
            actor: "taxis-verify-exec".to_owned(),
            mod_id: "verify_exec".to_owned(),
            tkcv: AuditTkcvVerdict {
                cfg: true,
                alloc: 0,
                viol: 0,
            },
            ikce: AuditIkceVerdict {
                mut_kill: Some(1.0),
                roundtrip: true,
                taut: 0,
            },
            score: AuditScore {
                net: 0.0,
                cred: 100.0,
                ci_lo: 1.0,
                d_norm: 0.0,
                quar: false,
                turn: 0.0,
            },
        });
        record.sign(&secret);
        let digest = compute_sm3_hex(&record.canonical_payload());
        write_measured_receipt(ctx, cmd_str, exec_res.duration_ms, &digest, &record);

        if ctx.json_mode {
            print_json(&serde_json::json!({
                "engine": "taxis",
                "ok": true,
                "operation": "verify_exec",
                "measured": true,
                "command": cmd_str,
                "exit_code": 0,
                "duration_ms": exec_res.duration_ms,
                "receipt_digest": digest,
                "output_tail": exec_res.output_tail,
            }));
        } else {
            println!(
                "[PASS] verify --exec succeeded in {} ms (digest={})",
                exec_res.duration_ms,
                &digest[..12.min(digest.len())]
            );
        }
        return;
    }

    let quarantined_ids = if quarantine_on_fail {
        quarantine_dirty_workspace(ctx, &work_root, cmd_str)
    } else {
        Vec::new()
    };
    let rolled_back = rollback_on_fail && try_rollback_tracked_dirty(ctx, &work_root);

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": false,
            "exit_code": 1,
            "tag": CliTag::VERIFY_FAIL,
            "operation": "verify_exec",
            "measured": true,
            "timed_out": exec_res.timed_out,
            "command": cmd_str,
            "command_exit_code": exec_res.exit_code,
            "duration_ms": exec_res.duration_ms,
            "quarantined_ids": quarantined_ids,
            "rolled_back": rolled_back,
            "output_tail": exec_res.output_tail,
        }));
        std::process::exit(1);
    }

    reject(
        CliTag::VERIFY_FAIL,
        format!(
            "verify --exec failed (exit={}, timeout={}, quarantined={}):\n{}",
            exec_res.exit_code,
            exec_res.timed_out,
            quarantined_ids.len(),
            exec_res.output_tail
        ),
    );
}

fn inline_exec_arg(args: &[String]) -> Option<&str> {
    args.iter().find_map(|a| a.strip_prefix("--exec="))
}

fn resolve_short_rev(ctx: &CliContext) -> String {
    let dummy = CliContext {
        git_dir: ctx.git_dir.clone(),
        json_mode: false,
        args: Vec::new(),
    };
    RepoView::open(&dummy)
        .ok()
        .and_then(|v| v.effective_head_commit().ok().flatten())
        .map_or_else(
            || "00000000".to_owned(),
            |(_, oid)| oid.to_hex()[..8].to_owned(),
        )
}
