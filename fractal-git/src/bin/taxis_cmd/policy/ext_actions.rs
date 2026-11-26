//! Module: taxis_cmd::policy::ext_actions — Extension Taxonomy Policy CLI Handlers
//! File Path: src/bin/taxis_cmd/policy/ext_actions.rs
//! Architecture Role: Implements `taxis policy ext <list|set|remove|reset|strict-unknown>`
//!   mutations against the binary HMAC-SM3 policy vault.

use fg_core::models::{
    normalize_extension_key, AnalyzerDialect, AuditTreatment, ExtensionRule, FileArtifactKind,
    FileTaxonomyPolicy, HygienePolicy, ProjectionTreatment,
};
use fg_topology::{PolicyVaultState, PolicyVaultStore};
use fractal_git::constants::cli::CliTag;

use super::super::super::common::{fail_usage, find_arg_value, print_json, reject, CliContext};
use super::super::mutations::persist_updated_vault;
use super::super::{load_sealed_or_reject, require_authority};
use super::{parse_cli_bool, parse_cli_tenths, parse_cli_u16, parse_cli_u64};

pub(super) fn handle_ext_list(ctx: &CliContext) {
    let (taxonomy, revision) = match PolicyVaultStore::load_state(&ctx.git_dir) {
        PolicyVaultState::Sealed(loaded) => (
            loaded.payload.file_taxonomy.clone(),
            loaded.payload.revision,
        ),
        PolicyVaultState::UninitializedExternal => (FileTaxonomyPolicy::default(), 0),
        _ => {
            let loaded = load_sealed_or_reject(&ctx.git_dir, "ext list");
            (loaded.payload.file_taxonomy, loaded.payload.revision)
        }
    };

    if ctx.json_mode {
        let mut custom_rows = Vec::with_capacity(taxonomy.overrides.len());
        for rule in &taxonomy.overrides {
            custom_rows.push(ext_rule_to_json(rule));
        }
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "policy_ext_list",
            "revision": revision,
            "strict_reject_unknown_extensions": taxonomy.strict_reject_unknown_extensions,
            "builtin_sample_extensions": [".rs", ".ts", ".tsx", ".mts", ".cts", ".py", ".gd", ".sh", ".ps1", ".go", ".md", ".toml", ".json", ".yaml", ".js", ".tmp"],
            "overrides": custom_rows,
        }));
        return;
    }

    println!("=== Taxis Binary File Extension Taxonomy (TXPF v4, rev={revision}) ===");
    println!(
        "  Strict Reject Unknown Extensions : {}",
        taxonomy.strict_reject_unknown_extensions
    );
    println!("  Built-in Source AST/ELOC         : .rs, .ts, .tsx, .mts, .cts, .py, .gd, .sh, .bash, .zsh, .ps1, .psm1, .psd1");
    println!("  Built-in Source ELOC-Only        : .go, .c, .cc, .cpp, .h, .hpp, .java, .kt");
    println!("  Built-in Documentation/Manifest  : .md, .mdx, .txt, .rst, .toml, .yaml, .yml, .json (50% weight, min exempt)");
    println!("  Built-in Non-Kernel / Controlled : .js/.jsx/.mjs/.cjs (strict blocked), Cargo.lock/package-lock.json, .png/.jpg/.svg");
    if taxonomy.overrides.is_empty() {
        println!("  Vault Custom Overrides           : <none>");
    } else {
        println!("  Vault Custom Overrides ({}):", taxonomy.overrides.len());
        for rule in &taxonomy.overrides {
            println!(
                "    - {:14} kind={:7} audit={:6} proj={:9} dialect={:6} strict={} max_bytes={} weight={:.2}x",
                rule.extension,
                rule.kind.as_str(),
                rule.audit_treatment.as_str(),
                rule.projection_treatment.as_str(),
                rule.dialect.as_str(),
                rule.allow_commit_in_strict,
                rule.max_file_bytes,
                f64::from(rule.batch_add_weight_bps) / 10_000.0,
            );
        }
    }
}

pub(super) fn handle_ext_set(ctx: &CliContext) {
    let Some(raw_ext) = ctx.args.get(2) else {
        fail_usage(
            "taxis policy ext set <ext> --kind <source|doc|invalid> [--new-ceiling <f64>] [--existing-ceiling <f64>] [--refactor-ceiling <f64>] [--del-ceiling <f64>] [--add-floor <f64>] [--weight-bps <u16>] [--batch-weight-bps <u16>] [--max-bytes <u64>] [--ast-audit <bool>] [--density <bool>] [--allow-strict <bool>] [--allow-projection <bool>] [--exempt-min <bool>]",
        );
    };
    let Some(raw_kind) = find_arg_value(&ctx.args, &["--kind", "-k"]) else {
        fail_usage("missing required '--kind <source|doc|invalid>' for 'taxis policy ext set'");
    };
    let Some(kind) = FileArtifactKind::parse_str(raw_kind) else {
        reject(
            CliTag::ERROR,
            format!("invalid artifact kind '{raw_kind}'; expected source, doc, or invalid"),
        );
    };

    let mut rule = match FileTaxonomyPolicy::template_rule(raw_ext, kind) {
        Ok(template) => template,
        Err(err) => reject(CliTag::ERROR, err.to_string()),
    };
    apply_ext_cli_flags(&ctx.args[3..], &mut rule);
    if let Err(err) = rule.validate() {
        reject(CliTag::ERROR, err.to_string());
    }

    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "ext set");
    let probe_path = build_probe_path(&rule.extension);
    let previous = loaded
        .payload
        .file_taxonomy
        .classify_path(&probe_path, false);
    let relaxes_policy = loaded.payload.locked_by_authority
        || rule.audit_treatment < previous.audit_treatment
        || (!rule.enforce_ast_audit && previous.enforce_ast_audit)
        || (!rule.enforce_density_guard && previous.enforce_density_guard)
        || (rule.allow_commit_in_strict && !previous.allow_commit_in_strict)
        || (rule.allow_in_agent_projection && !previous.allow_in_agent_projection)
        || (rule.min_batch_turnover_exempt && !previous.min_batch_turnover_exempt)
        || rule.new_file_add_ceiling_tenths > previous.new_file_add_ceiling_tenths
        || rule.existing_add_ceiling_tenths > previous.existing_add_ceiling_tenths
        || rule.refactor_add_ceiling_tenths > previous.refactor_add_ceiling_tenths
        || rule.file_del_ceiling_tenths > previous.file_del_ceiling_tenths
        || rule.file_add_floor_tenths < previous.file_add_floor_tenths
        || rule.projection_weight_bps < previous.projection_weight_bps
        || rule.batch_add_weight_bps < previous.batch_add_weight_bps
        || rule.max_file_bytes > previous.max_file_bytes;
    if relaxes_policy {
        require_authority(ctx, "ext set");
    }

    if let Err(err) = loaded.payload.file_taxonomy.upsert_override(rule) {
        reject(CliTag::ERROR, err.to_string());
    }
    persist_updated_vault(ctx, "ext_set", &mut loaded);
}

fn build_probe_path(extension_key: &str) -> String {
    if let Some(stem) = extension_key.strip_prefix("prefix:") {
        return format!("{stem}x");
    }
    if let Some(exact_name) = extension_key.strip_prefix("exact:") {
        return exact_name.to_owned();
    }
    let is_special_or_dotfile = !extension_key.starts_with('.')
        || matches!(
            extension_key,
            ".ds_store"
                | ".editorconfig"
                | ".env"
                | ".gitattributes"
                | ".gitignore"
                | ".gitmodules"
        );
    if is_special_or_dotfile {
        extension_key.to_owned()
    } else {
        format!("probe{extension_key}")
    }
}

pub(super) fn handle_ext_remove(ctx: &CliContext) {
    let Some(raw_ext) = ctx.args.get(2) else {
        fail_usage("taxis policy ext remove <ext>");
    };
    let key = match normalize_extension_key(raw_ext) {
        Ok(norm) => norm,
        Err(err) => reject(CliTag::ERROR, err.to_string()),
    };
    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "ext remove");
    require_authority(ctx, "ext remove");
    let removed = match loaded.payload.file_taxonomy.remove_override(&key) {
        Ok(flag) => flag,
        Err(err) => reject(CliTag::ERROR, err.to_string()),
    };
    if !removed {
        reject(
            CliTag::ERROR,
            format!("no custom taxonomy override registered for '{key}'"),
        );
    }
    persist_updated_vault(ctx, "ext_remove", &mut loaded);
}

pub(super) fn handle_ext_reset(ctx: &CliContext) {
    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "ext reset");
    require_authority(ctx, "ext reset");
    loaded.payload.file_taxonomy = FileTaxonomyPolicy::default();
    persist_updated_vault(ctx, "ext_reset", &mut loaded);
}

pub(super) fn handle_ext_inspect(ctx: &CliContext) {
    let Some(rel_path) = ctx.args.get(2) else {
        fail_usage("taxis policy ext inspect <path> [--binary]");
    };
    let is_binary = ctx.args.iter().any(|arg| arg == "--binary");
    let (taxonomy, hygiene) = match PolicyVaultStore::load_state(&ctx.git_dir) {
        PolicyVaultState::Sealed(loaded) => {
            (loaded.payload.file_taxonomy, loaded.payload.hygiene_policy)
        }
        _ => (FileTaxonomyPolicy::default(), HygienePolicy::default()),
    };
    let caps = hygiene.effective_capabilities();
    let resolved = taxonomy.classify_for_hygiene(rel_path, is_binary, caps);
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "policy_ext_inspect",
            "path": rel_path,
            "binary": is_binary,
            "hygiene_profile": hygiene.profile.as_str(),
            "kind": resolved.kind.as_str(),
            "matched_known": resolved.matched_known,
            "has_explicit_override": resolved.has_explicit_override,
            "audit_treatment": resolved.audit_treatment.as_str(),
            "projection_treatment": resolved.projection_treatment.as_str(),
            "dialect": resolved.dialect.as_str(),
            "allow_in_agent_projection": resolved.allow_in_agent_projection,
            "allow_commit_in_strict": resolved.allow_commit_in_strict,
            "projection_weight_bps": resolved.projection_weight_bps,
            "max_file_bytes": resolved.max_file_bytes,
        }));
        return;
    }
    println!("Path                 : {rel_path}");
    println!("Hygiene Profile      : {}", hygiene.profile.as_str());
    println!("Artifact Kind        : {}", resolved.kind.as_str());
    println!(
        "Audit Treatment      : {}",
        resolved.audit_treatment.as_str()
    );
    println!(
        "Projection Treatment : {}",
        resolved.projection_treatment.as_str()
    );
    println!("Analyzer Dialect     : {}", resolved.dialect.as_str());
    println!("Allow Strict Commit  : {}", resolved.allow_commit_in_strict);
    println!("Explicit Override    : {}", resolved.has_explicit_override);
}

pub(super) fn handle_ext_strict_unknown(ctx: &CliContext) {
    let Some(raw_flag) = ctx.args.get(2) else {
        fail_usage("taxis policy ext strict-unknown <true|false>");
    };
    let flag = parse_cli_bool("strict-unknown", raw_flag);
    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "ext strict-unknown");
    if loaded.payload.locked_by_authority || !flag {
        require_authority(ctx, "ext strict-unknown");
    }
    loaded
        .payload
        .file_taxonomy
        .strict_reject_unknown_extensions = flag;
    persist_updated_vault(ctx, "ext_strict_unknown", &mut loaded);
}

fn apply_ext_cli_flags(args: &[String], rule: &mut ExtensionRule) {
    if let Some(v) = find_arg_value(args, &["--new-ceiling"]) {
        rule.new_file_add_ceiling_tenths = parse_cli_tenths("--new-ceiling", v);
    }
    if let Some(v) = find_arg_value(args, &["--existing-ceiling"]) {
        rule.existing_add_ceiling_tenths = parse_cli_tenths("--existing-ceiling", v);
    }
    if let Some(v) = find_arg_value(args, &["--refactor-ceiling"]) {
        rule.refactor_add_ceiling_tenths = parse_cli_tenths("--refactor-ceiling", v);
    }
    if let Some(v) = find_arg_value(args, &["--del-ceiling"]) {
        rule.file_del_ceiling_tenths = parse_cli_tenths("--del-ceiling", v);
    }
    if let Some(v) = find_arg_value(args, &["--add-floor"]) {
        rule.file_add_floor_tenths = parse_cli_tenths("--add-floor", v);
    }
    if let Some(v) = find_arg_value(args, &["--weight-bps"]) {
        rule.projection_weight_bps = parse_cli_u16("--weight-bps", v);
    }
    if let Some(v) = find_arg_value(args, &["--batch-weight-bps"]) {
        rule.batch_add_weight_bps = parse_cli_u16("--batch-weight-bps", v);
    }
    if let Some(v) = find_arg_value(args, &["--max-bytes"]) {
        rule.max_file_bytes = parse_cli_u64("--max-bytes", v);
    }
    if let Some(v) = find_arg_value(args, &["--audit"]) {
        rule.audit_treatment = AuditTreatment::parse_str(v).unwrap_or_else(|| {
            reject(
                CliTag::ERROR,
                format!("invalid --audit '{v}'; expected exempt, binary, secret, eloc, or ast"),
            )
        });
        rule.enforce_ast_audit = matches!(rule.audit_treatment, AuditTreatment::AstDeep);
    }
    if let Some(v) = find_arg_value(args, &["--projection"]) {
        rule.projection_treatment = ProjectionTreatment::parse_str(v).unwrap_or_else(|| {
            reject(
                CliTag::ERROR,
                format!(
                    "invalid --projection '{v}'; expected excluded, virtual, shared-ro, or writable"
                ),
            )
        });
        rule.allow_in_agent_projection =
            matches!(rule.projection_treatment, ProjectionTreatment::Writable);
    }
    if let Some(v) = find_arg_value(args, &["--dialect"]) {
        rule.dialect = AnalyzerDialect::parse_str(v)
            .unwrap_or_else(|| reject(CliTag::ERROR, format!("invalid --dialect '{v}'")));
    }
    if let Some(v) = find_arg_value(args, &["--ast-audit"]) {
        rule.enforce_ast_audit = parse_cli_bool("--ast-audit", v);
        if rule.enforce_ast_audit {
            rule.audit_treatment = AuditTreatment::AstDeep;
        } else if rule.audit_treatment == AuditTreatment::AstDeep {
            rule.audit_treatment = AuditTreatment::TextEloc;
        }
    }
    if let Some(v) = find_arg_value(args, &["--density"]) {
        rule.enforce_density_guard = parse_cli_bool("--density", v);
    }
    if let Some(v) = find_arg_value(args, &["--allow-strict"]) {
        rule.allow_commit_in_strict = parse_cli_bool("--allow-strict", v);
    }
    if let Some(v) = find_arg_value(args, &["--allow-projection"]) {
        rule.allow_in_agent_projection = parse_cli_bool("--allow-projection", v);
        rule.projection_treatment = if rule.allow_in_agent_projection {
            ProjectionTreatment::Writable
        } else {
            ProjectionTreatment::Excluded
        };
    }
    if let Some(v) = find_arg_value(args, &["--exempt-min"]) {
        rule.min_batch_turnover_exempt = parse_cli_bool("--exempt-min", v);
    }
}

fn ext_rule_to_json(rule: &ExtensionRule) -> serde_json::Value {
    serde_json::json!({
        "extension": rule.extension,
        "kind": rule.kind.as_str(),
        "audit_treatment": rule.audit_treatment.as_str(),
        "projection_treatment": rule.projection_treatment.as_str(),
        "dialect": rule.dialect.as_str(),
        "allow_in_agent_projection": rule.allow_in_agent_projection,
        "allow_commit_in_strict": rule.allow_commit_in_strict,
        "enforce_ast_audit": rule.enforce_ast_audit,
        "enforce_density_guard": rule.enforce_density_guard,
        "min_batch_turnover_exempt": rule.min_batch_turnover_exempt,
        "projection_weight_bps": rule.projection_weight_bps,
        "batch_add_weight_bps": rule.batch_add_weight_bps,
        "file_add_floor": f64::from(rule.file_add_floor_tenths) / 10.0,
        "new_file_add_ceiling": f64::from(rule.new_file_add_ceiling_tenths) / 10.0,
        "existing_add_ceiling": f64::from(rule.existing_add_ceiling_tenths) / 10.0,
        "refactor_add_ceiling": f64::from(rule.refactor_add_ceiling_tenths) / 10.0,
        "file_del_ceiling": f64::from(rule.file_del_ceiling_tenths) / 10.0,
        "max_file_bytes": rule.max_file_bytes,
    })
}
