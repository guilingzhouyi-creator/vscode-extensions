//! Module: taxis_cmd::policy::hook_actions — Vault-Authenticated Custom Hook CLI
//! File Path: src/bin/taxis_cmd/policy/hook_actions.rs
//! Architecture Role: Implements `taxis policy hook <list|add|enable|disable|remove>` mutations
//!   against the TXPF v4 binary vault under strict human authority protection.

use fg_core::models::{
    CustomHookFailureMode, CustomHookSpec, HookPhase, HookTierFilter,
    DEFAULT_CUSTOM_HOOK_TIMEOUT_MS, MAX_CUSTOM_HOOK_OUTPUT_BYTES,
};
use fg_topology::{PolicyVaultState, PolicyVaultStore};
use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_usage, find_arg_value, print_json, reject, CliContext};
use super::hook_parse::{
    build_runtime_from_flags, hook_spec_to_json, parse_audit_mask, parse_ext_list,
    parse_projection_mask,
};
use super::mutations::persist_updated_vault;
use super::{load_sealed_or_reject, require_authority};

/// Dispatches `taxis policy hook <list|add|enable|disable|remove>`.
pub(super) fn handle_policy_hook(ctx: &CliContext) {
    let sub = ctx.args.get(1).map_or("list", String::as_str);
    match sub {
        "list" | "ls" => handle_hook_list(ctx),
        "add" | "register" => handle_hook_add(ctx),
        "enable" => handle_hook_toggle(ctx, true),
        "disable" => handle_hook_toggle(ctx, false),
        "remove" | "rm" => handle_hook_remove(ctx),
        other => fail_usage(format!(
            "unknown 'policy hook' subcommand '{other}'; use list, add, enable, disable, or remove"
        )),
    }
}

fn handle_hook_list(ctx: &CliContext) {
    let (registry, revision) = match PolicyVaultStore::load_state(&ctx.git_dir) {
        PolicyVaultState::Sealed(loaded) => (loaded.payload.custom_hooks, loaded.payload.revision),
        PolicyVaultState::UninitializedExternal => (Default::default(), 0),
        _ => {
            let loaded = load_sealed_or_reject(&ctx.git_dir, "hook list");
            (loaded.payload.custom_hooks, loaded.payload.revision)
        }
    };

    if ctx.json_mode {
        let rows: Vec<serde_json::Value> = registry.hooks.iter().map(hook_spec_to_json).collect();
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "policy_hook_list",
            "revision": revision,
            "count": rows.len(),
            "hooks": rows,
        }));
        return;
    }

    println!("=== Taxis Kernel-Controlled Custom Hooks (TXPF v4, rev={revision}) ===");
    if registry.hooks.is_empty() {
        println!("  (no custom hooks registered)");
        return;
    }
    let mut ext_buf = String::new();
    for spec in &registry.hooks {
        let state = if spec.enabled { "on " } else { "off" };
        ext_buf.clear();
        if spec.target_extensions.is_empty() {
            ext_buf.push('*');
        } else {
            for (idx, ext) in spec.target_extensions.iter().enumerate() {
                if idx > 0 {
                    ext_buf.push(',');
                }
                ext_buf.push_str(ext);
            }
        }
        println!(
            "  [{state}] {:20} phase={:22} prio={:<3} mode={:18} exts={ext_buf}",
            spec.id,
            spec.phase.as_str(),
            spec.priority,
            spec.failure_mode.as_str(),
        );
    }
}

fn handle_hook_add(ctx: &CliContext) {
    let flags = &ctx.args[2..];
    let Some(id) = find_arg_value(flags, &["--id"]) else {
        fail_usage(
            "taxis policy hook add --id <kebab-id> --phase <phase> (--rule <kind> --pattern <val> | --program <prog> [--arg <a1> ...] [--pin-file <path>]) [--tier <any|sub-to-card|card-to-cell|cell-to-trunk>] [--ext <.rs,.proto>] [--audit <ast,eloc,secret>] [--projection <writable,shared-ro>] [--priority <u16>] [--timeout-ms <u32>] [--mode <fail-closed|advisory-warn|quarantine-and-block>] [--no-skip]",
        );
    };
    let Some(raw_phase) = find_arg_value(flags, &["--phase"]) else {
        fail_usage("missing required '--phase <phase>' for 'taxis policy hook add'");
    };
    let Some(phase) = HookPhase::parse_str(raw_phase) else {
        reject(CliTag::ERROR, format!("unknown hook phase '{raw_phase}'"));
    };
    let tier_filter = find_arg_value(flags, &["--tier"])
        .map(|raw| {
            HookTierFilter::parse_str(raw)
                .unwrap_or_else(|| reject(CliTag::ERROR, format!("invalid --tier '{raw}'")))
        })
        .unwrap_or(HookTierFilter::Any);

    let failure_mode = find_arg_value(flags, &["--mode", "--failure-mode"])
        .map(|raw| {
            CustomHookFailureMode::parse_str(raw)
                .unwrap_or_else(|| reject(CliTag::ERROR, format!("invalid --mode '{raw}'")))
        })
        .unwrap_or(CustomHookFailureMode::FailClosed);

    let priority = find_arg_value(flags, &["--priority"])
        .map(|raw| {
            raw.parse::<u16>()
                .unwrap_or_else(|_| reject(CliTag::ERROR, format!("invalid --priority '{raw}'")))
        })
        .unwrap_or(100);
    let timeout_ms = find_arg_value(flags, &["--timeout-ms"])
        .map(|raw| {
            raw.parse::<u32>()
                .unwrap_or_else(|_| reject(CliTag::ERROR, format!("invalid --timeout-ms '{raw}'")))
        })
        .unwrap_or(DEFAULT_CUSTOM_HOOK_TIMEOUT_MS);

    let target_extensions = parse_ext_list(find_arg_value(flags, &["--ext", "--extensions"]));
    let target_audit_mask = parse_audit_mask(find_arg_value(flags, &["--audit"]));
    let target_projection_mask = parse_projection_mask(find_arg_value(flags, &["--projection"]));
    let allow_no_verify_skip = !flags.iter().any(|arg| arg == "--no-skip");

    // Verify human authority BEFORE touching disk for `--pin-file` or mutating the vault.
    require_authority(ctx, "hook add");
    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "hook add");
    let runtime = build_runtime_from_flags(ctx, flags);

    let spec = CustomHookSpec {
        id: id.to_owned(),
        enabled: true,
        phase,
        tier_filter,
        target_audit_mask,
        target_projection_mask,
        target_extensions,
        priority,
        timeout_ms,
        max_output_bytes: MAX_CUSTOM_HOOK_OUTPUT_BYTES,
        failure_mode,
        allow_no_verify_skip,
        runtime,
    };
    if let Err(err) = spec.validate() {
        reject(CliTag::ERROR, err.to_string());
    }

    if let Err(err) = loaded.payload.custom_hooks.upsert(spec) {
        reject(CliTag::ERROR, err.to_string());
    }
    persist_updated_vault(ctx, "hook_add", &mut loaded);
}

fn handle_hook_toggle(ctx: &CliContext, enabled: bool) {
    let action = if enabled {
        "hook enable"
    } else {
        "hook disable"
    };
    let Some(id) = ctx.args.get(2) else {
        fail_usage(format!("taxis policy {action} <hook-id>"));
    };
    let mut loaded = load_sealed_or_reject(&ctx.git_dir, action);
    require_authority(ctx, action);
    if !loaded.payload.custom_hooks.set_enabled(id, enabled) {
        reject(
            CliTag::ERROR,
            format!("no custom hook registered with id '{id}'"),
        );
    }
    persist_updated_vault(
        ctx,
        if enabled {
            "hook_enable"
        } else {
            "hook_disable"
        },
        &mut loaded,
    );
}

fn handle_hook_remove(ctx: &CliContext) {
    let Some(id) = ctx.args.get(2) else {
        fail_usage("taxis policy hook remove <hook-id>");
    };
    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "hook remove");
    require_authority(ctx, "hook remove");
    if !loaded.payload.custom_hooks.remove(id) {
        reject(
            CliTag::ERROR,
            format!("no custom hook registered with id '{id}'"),
        );
    }
    persist_updated_vault(ctx, "hook_remove", &mut loaded);
}
