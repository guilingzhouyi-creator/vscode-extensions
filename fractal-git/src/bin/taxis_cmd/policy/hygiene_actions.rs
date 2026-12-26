//! Module: taxis_cmd::policy::hygiene_actions — Hygiene Profile & Log-GC Policy CLI
//! File Path: src/bin/taxis_cmd/policy/hygiene_actions.rs
//! Architecture Role: Implements `taxis policy hygiene <show|set>` and
//!   `taxis policy log-gc <show|set>` mutations against the TXPF v4 binary vault.

use fg_core::models::{HygieneCapabilities, HygienePolicy, HygieneProfile, LogRetentionPolicy};
use fg_topology::{PolicyVaultState, PolicyVaultStore};
use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_usage, find_arg_value, print_json, reject, CliContext};
use super::mutations::persist_updated_vault;
use super::{load_sealed_or_reject, require_authority};

/// Dispatches `taxis policy hygiene <show|set>`.
pub(super) fn handle_policy_hygiene(ctx: &CliContext) {
    let sub = ctx.args.get(1).map_or("show", String::as_str);
    match sub {
        "show" | "status" => handle_hygiene_show(ctx),
        "set" => handle_hygiene_set(ctx),
        other => fail_usage(format!(
            "unknown 'policy hygiene' subcommand '{other}'; use show or set"
        )),
    }
}

/// Dispatches `taxis policy log-gc <show|set>`.
pub(super) fn handle_policy_log_gc(ctx: &CliContext) {
    let sub = ctx.args.get(1).map_or("show", String::as_str);
    match sub {
        "show" | "status" => handle_log_gc_show(ctx),
        "set" => handle_log_gc_set(ctx),
        other => fail_usage(format!(
            "unknown 'policy log-gc' subcommand '{other}'; use show or set"
        )),
    }
}

fn handle_hygiene_show(ctx: &CliContext) {
    let (hygiene, revision) = match PolicyVaultStore::load_state(&ctx.git_dir) {
        PolicyVaultState::Sealed(loaded) => {
            (loaded.payload.hygiene_policy, loaded.payload.revision)
        }
        PolicyVaultState::UninitializedExternal => (HygienePolicy::default(), 0),
        _ => {
            let loaded = load_sealed_or_reject(&ctx.git_dir, "hygiene show");
            (loaded.payload.hygiene_policy, loaded.payload.revision)
        }
    };
    let effective = hygiene.effective_capabilities();
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "policy_hygiene_show",
            "revision": revision,
            "profile": hygiene.profile.as_str(),
            "enable_mask": hygiene.enable_mask,
            "disable_mask": hygiene.disable_mask,
            "effective_capabilities": effective.active_names(),
        }));
        return;
    }
    println!("=== Taxis Hygiene Profile (TXPF v4, rev={revision}) ===");
    println!("  Profile              : {}", hygiene.profile.as_str());
    println!(
        "  Effective Checks     : {}",
        effective.active_names().join(", ")
    );
}

fn handle_hygiene_set(ctx: &CliContext) {
    let Some(raw_profile) = ctx.args.get(2) else {
        fail_usage(
            "taxis policy hygiene set <minimal|relaxed|standard|strict> [--enable <flag,flag>] [--disable <flag,flag>]",
        );
    };
    let Some(profile) = HygieneProfile::parse_str(raw_profile) else {
        reject(
            CliTag::ERROR,
            format!("invalid hygiene profile '{raw_profile}'; expected minimal, relaxed, standard, or strict"),
        );
    };
    let enable_mask =
        find_arg_value(&ctx.args[3..], &["--enable"]).map_or(0u16, parse_capability_mask);
    let disable_mask =
        find_arg_value(&ctx.args[3..], &["--disable"]).map_or(0u16, parse_capability_mask);

    let next = HygienePolicy {
        profile,
        enable_mask,
        disable_mask,
    };
    if let Err(err) = next.validate() {
        reject(CliTag::ERROR, err.to_string());
    }

    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "hygiene set");
    let prev_caps = loaded
        .payload
        .hygiene_policy
        .effective_capabilities()
        .bits();
    let next_caps = next.effective_capabilities().bits();
    let relaxes = loaded.payload.locked_by_authority || (prev_caps & !next_caps) != 0;
    if relaxes {
        require_authority(ctx, "hygiene set");
    }
    loaded.payload.hygiene_policy = next;
    persist_updated_vault(ctx, "hygiene_set", &mut loaded);
}

fn handle_log_gc_show(ctx: &CliContext) {
    let (ret, revision) = match PolicyVaultStore::load_state(&ctx.git_dir) {
        PolicyVaultState::Sealed(loaded) => (loaded.payload.log_retention, loaded.payload.revision),
        PolicyVaultState::UninitializedExternal => (LogRetentionPolicy::default(), 0),
        _ => {
            let loaded = load_sealed_or_reject(&ctx.git_dir, "log-gc show");
            (loaded.payload.log_retention, loaded.payload.revision)
        }
    };
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "policy_log_gc_show",
            "revision": revision,
            "auto_gc_enabled": ret.auto_gc_enabled,
            "anomaly_window_days": ret.anomaly_window_days,
            "lossy_compress_after_days": ret.lossy_compress_after_days,
            "expire_after_days": ret.expire_after_days,
            "max_hot_disk_bytes": ret.max_hot_disk_bytes,
        }));
        return;
    }
    println!("=== Taxis Structured Log Disk-GC Policy (TXPF v4, rev={revision}) ===");
    println!("  Auto Disk GC Enabled     : {}", ret.auto_gc_enabled);
    println!(
        "  Anomaly Pin Window       : ±{} days (immune to GC)",
        ret.anomaly_window_days
    );
    println!(
        "  Lossy Compression After  : {} days",
        ret.lossy_compress_after_days
    );
    println!(
        "  Natural Disk Expiry      : {} days",
        ret.expire_after_days
    );
    println!(
        "  Hot Segment Byte Budget  : {} bytes",
        ret.max_hot_disk_bytes
    );
}

fn handle_log_gc_set(ctx: &CliContext) {
    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "log-gc set");
    let prev = loaded.payload.log_retention;
    let mut next = prev;
    let flags = &ctx.args[2..];
    if let Some(v) = find_arg_value(flags, &["--auto", "--enabled"]) {
        next.auto_gc_enabled = match v.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "on" | "yes" => true,
            "false" | "0" | "off" | "no" => false,
            _ => reject(CliTag::ERROR, format!("invalid boolean '{v}' for --auto")),
        };
    }
    if let Some(v) = find_arg_value(flags, &["--anomaly-window-days"]) {
        next.anomaly_window_days = parse_u16_arg("--anomaly-window-days", v);
    }
    if let Some(v) = find_arg_value(flags, &["--lossy-days"]) {
        next.lossy_compress_after_days = parse_u16_arg("--lossy-days", v);
    }
    if let Some(v) = find_arg_value(flags, &["--expire-days"]) {
        next.expire_after_days = parse_u16_arg("--expire-days", v);
    }
    if let Some(v) = find_arg_value(flags, &["--max-hot-bytes"]) {
        next.max_hot_disk_bytes = v.trim().parse::<u64>().unwrap_or_else(|_| {
            reject(
                CliTag::ERROR,
                format!("invalid u64 '{v}' for --max-hot-bytes"),
            )
        });
    }
    if let Err(err) = next.validate() {
        reject(CliTag::ERROR, err.to_string());
    }
    let relaxes_retention = loaded.payload.locked_by_authority
        || next.anomaly_window_days < prev.anomaly_window_days
        || next.lossy_compress_after_days < prev.lossy_compress_after_days
        || next.expire_after_days < prev.expire_after_days
        || next.max_hot_disk_bytes < prev.max_hot_disk_bytes
        || (next.auto_gc_enabled && !prev.auto_gc_enabled);
    if relaxes_retention {
        require_authority(ctx, "log-gc set");
    }
    loaded.payload.log_retention = next;
    persist_updated_vault(ctx, "log_gc_set", &mut loaded);
}

fn parse_capability_mask(csv: &str) -> u16 {
    let mut mask = 0u16;
    for flag_name in csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match HygieneCapabilities::parse_flag_bit(flag_name) {
            Some(bit) => mask |= bit,
            None => reject_unknown_hygiene_flag(flag_name),
        }
    }
    mask
}

#[cold]
fn reject_unknown_hygiene_flag(flag_name: &str) -> ! {
    reject(
        CliTag::ERROR,
        format!("unknown hygiene capability flag '{flag_name}'"),
    )
}

fn parse_u16_arg(flag: &str, raw: &str) -> u16 {
    raw.trim()
        .parse::<u16>()
        .unwrap_or_else(|_| reject(CliTag::ERROR, format!("invalid u16 '{raw}' for {flag}")))
}
