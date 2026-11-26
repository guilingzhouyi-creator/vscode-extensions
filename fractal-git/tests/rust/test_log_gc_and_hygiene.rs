//! Integration Suite: HygieneProfile Decoupling & JJ-Style Structured Log 7d/14d Disk GC
//!   with ±3d Anomaly Pinning.
//! File Path: tests/rust/test_log_gc_and_hygiene.rs

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Output;
use std::sync::Arc;

use fg_core::models::{
    current_unix_seconds, ActorIdentity, FileTaxonomyPolicy, HookPhase, HygieneProfile,
    LogRetentionPolicy, ProjectionTier, TaxisPolicy,
};
use fg_gate::{
    AutoAuditHook, HookContext, HookPipeline, HookTier, WorktreeScopeHook, WorktreeScopeInput,
};
use fg_storage::log_gc::{unix_secs_to_day_key, SECONDS_PER_DAY};
use fg_storage::{
    record_structured_op, LogOutcome, LogRecordClass, StructuredOpLogRecord, ANOMALY_TRACE_SUBDIR,
    NORMAL_OPS_LOG_SUBDIR,
};
use fg_topology::ScopeProjection;

use crate::cli_harness::{scratch_scoped_dir, taxis_cmd_in};

const TEST_SECRET_HEX: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";

fn run_taxis_secret(cwd: &Path, args: &[&str], secret: Option<&str>) -> Output {
    let mut cmd = taxis_cmd_in(cwd, args);
    cmd.env("TAXIS_NO_DAEMON", "1");
    if let Some(val) = secret {
        cmd.env("TAXIS_AUTHORITY_SECRET", val);
    }
    cmd.output().expect("spawn taxis CLI")
}

fn assert_ok(out: &Output, label: &str) {
    assert!(
        out.status.success(),
        "{label} expected exit 0, got {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn seed_strict_repo(repo: &Path) {
    assert_ok(
        &run_taxis_secret(
            repo,
            &["init", "--dev", "--strict", "--lock-policy"],
            Some(TEST_SECRET_HEX),
        ),
        "taxis init strict",
    );
    assert_ok(
        &run_taxis_secret(
            repo,
            &["config", "core.authoritysecret", TEST_SECRET_HEX],
            Some(TEST_SECRET_HEX),
        ),
        "pin authoritysecret",
    );
}

fn eval_hygiene_pipeline(
    profile: HygieneProfile,
    paths: &[String],
    blobs: &BTreeMap<String, Vec<u8>>,
) -> bool {
    let meta: Vec<(String, u64, bool)> = paths
        .iter()
        .map(|p| (p.clone(), blobs.get(p).map_or(0, |b| b.len() as u64), false))
        .collect();
    let scope_input = WorktreeScopeInput {
        worktree_path: String::new(),
        projection_tier: ProjectionTier::SystemTrunk,
        scope: ScopeProjection::full(),
        staged_paths: paths.to_vec(),
        staged_file_meta: meta,
        taxonomy: FileTaxonomyPolicy::default(),
        is_strict: true,
    };
    let mut pipeline = HookPipeline::new();
    pipeline.register(Arc::new(WorktreeScopeHook::with_input(scope_input)));
    pipeline.register(Arc::new(AutoAuditHook::new(HookTier::SubToCard)));

    let actor = ActorIdentity::human("Dev", "dev@local", "hygiene-test");
    let policy = TaxisPolicy::strict_default();
    let ctx = HookContext {
        phase: HookPhase::PreCommit,
        tier: HookTier::SubToCard,
        source_ref: "refs/heads/dev",
        target_ref: "refs/heads/main",
        actor: &actor,
        policy: &policy,
        hygiene: Some(profile.default_capabilities()),
        taxonomy: None,
        custom_hooks: None,
        staged_files: paths,
        commit_message: None,
        work_root: None,
        staged_blobs: Some(blobs),
    };
    !pipeline
        .evaluate_phase_layered(&ctx, false, None)
        .expect("evaluate pipeline")
        .blocked
}

#[test]
fn hygiene_profile_standard_allows_js_and_wgsl_while_strict_rejects() {
    let guard = scratch_scoped_dir("log_gc_hygiene", "hygiene_decouple");
    let repo = guard.path();
    seed_strict_repo(repo);

    for path in ["web/app.js", "shaders/tri.wgsl"] {
        let out = run_taxis_secret(repo, &["policy", "ext", "inspect", path, "--json"], None);
        assert_ok(&out, "strict inspect");
        let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse json");
        assert_eq!(parsed["hygiene_profile"], "strict");
        assert_eq!(
            parsed["allow_commit_in_strict"], false,
            "strict must reject {path}"
        );
    }

    assert_ok(
        &run_taxis_secret(
            repo,
            &["policy", "hygiene", "set", "standard"],
            Some(TEST_SECRET_HEX),
        ),
        "policy hygiene set standard",
    );
    let show_out = run_taxis_secret(repo, &["policy", "hygiene", "show", "--json"], None);
    assert_ok(&show_out, "policy hygiene show");
    let show_json: serde_json::Value = serde_json::from_slice(&show_out.stdout).expect("json");
    assert_eq!(show_json["profile"], "standard");

    for path in ["web/app.js", "shaders/tri.wgsl"] {
        let out = run_taxis_secret(repo, &["policy", "ext", "inspect", path, "--json"], None);
        assert_ok(&out, "standard inspect");
        let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).expect("parse json");
        assert_eq!(parsed["hygiene_profile"], "standard");
        assert_eq!(
            parsed["allow_commit_in_strict"], true,
            "standard must allow {path}"
        );
    }

    let paths = vec!["web/app.js".to_owned(), "shaders/tri.wgsl".to_owned()];
    let mut blobs = BTreeMap::new();
    blobs.insert(
        "web/app.js".to_owned(),
        b"export const answer = 42;\n".to_vec(),
    );
    blobs.insert(
        "shaders/tri.wgsl".to_owned(),
        b"@vertex fn vs_main() -> @builtin(position) vec4<f32> { return vec4<f32>(0.0); }\n"
            .to_vec(),
    );
    assert!(!eval_hygiene_pipeline(
        HygieneProfile::Strict,
        &paths,
        &blobs
    ));
    assert!(eval_hygiene_pipeline(
        HygieneProfile::Standard,
        &paths,
        &blobs
    ));
}

fn make_log_record(
    ts_secs: i64,
    op_id: &str,
    cmd: &str,
    outcome: LogOutcome,
    is_mutating: bool,
) -> StructuredOpLogRecord {
    StructuredOpLogRecord {
        ts_secs,
        op_id: op_id.to_owned(),
        cmd: cmd.to_owned(),
        outcome,
        is_mutating,
        rule_id: (outcome == LogOutcome::Anomaly).then(|| "FGT-SEC-HOOK-TAMPER".to_owned()),
        ref_name: Some("refs/fractal/cell/core/main".to_owned()),
        summary: format!("structured {cmd} payload detail for {op_id}"),
        class: LogRecordClass::Normal,
    }
}

#[test]
fn structured_log_tiered_disk_gc_pins_plus_minus_3d_anomalies_and_honors_auto_flag() {
    let guard = scratch_scoped_dir("log_gc_hygiene", "tiered_log_gc");
    let repo = guard.path();
    seed_strict_repo(repo);

    let git_dir = repo.join(".taxis");
    let retention = LogRetentionPolicy::default();
    let now = current_unix_seconds();
    let day = SECONDS_PER_DAY;
    let (ts_pre, ts_anom, ts_post) = (now - 22 * day, now - 20 * day, now - 18 * day);
    let (ts_exp15, ts_12d, ts_9d, ts_hot) =
        (now - 15 * day, now - 12 * day, now - 9 * day, now - day);

    record_structured_op(
        &git_dir,
        &retention,
        make_log_record(ts_pre, "op-pre2d", "commit", LogOutcome::Ok, true),
    )
    .expect("pre-2d");
    record_structured_op(
        &git_dir,
        &retention,
        make_log_record(ts_anom, "op-anom0", "pre-commit", LogOutcome::Anomaly, true),
    )
    .expect("anom");
    record_structured_op(
        &git_dir,
        &retention,
        make_log_record(ts_post, "op-post2", "reset", LogOutcome::Ok, true),
    )
    .expect("post+2d");
    record_structured_op(
        &git_dir,
        &retention,
        make_log_record(ts_exp15, "op-exp15", "status", LogOutcome::Ok, false),
    )
    .expect("exp-15d");

    for idx in 0..12 {
        let cmd_9 = if idx % 3 == 0 { "commit" } else { "status" };
        record_structured_op(
            &git_dir,
            &retention,
            make_log_record(
                ts_9d + idx,
                &format!("op-9d-{idx}"),
                cmd_9,
                LogOutcome::Ok,
                idx % 3 == 0,
            ),
        )
        .expect("9d");
        record_structured_op(
            &git_dir,
            &retention,
            make_log_record(
                ts_12d + idx,
                &format!("op-12d-{idx}"),
                "status",
                LogOutcome::Ok,
                false,
            ),
        )
        .expect("12d");
    }
    record_structured_op(
        &git_dir,
        &retention,
        make_log_record(ts_hot, "op-hot01", "commit", LogOutcome::Ok, true),
    )
    .expect("hot");

    let ops_dir = git_dir.join(NORMAL_OPS_LOG_SUBDIR);
    let (day_9, day_12, day_15) = (
        unix_secs_to_day_key(ts_9d),
        unix_secs_to_day_key(ts_12d),
        unix_secs_to_day_key(ts_exp15),
    );
    let raw_9_bytes = fs::metadata(ops_dir.join(format!("{day_9}.ndjson")))
        .expect("9d raw")
        .len();
    let raw_12_bytes = fs::metadata(ops_dir.join(format!("{day_12}.ndjson")))
        .expect("12d raw")
        .len();

    let gc_out = run_taxis_secret(repo, &["diagnostics", "gc", "--json"], None);
    assert_ok(&gc_out, "diagnostics gc --json");
    let gc_json: serde_json::Value = serde_json::from_slice(&gc_out.stdout).expect("parse gc json");
    assert_eq!(gc_json["skipped_disabled"], false);
    assert!(gc_json["hot_segments_kept"].as_u64().unwrap_or(0) >= 1);
    assert!(gc_json["lossy_compressed_segments"].as_u64().unwrap_or(0) >= 2);
    assert!(gc_json["expired_segments_deleted"].as_u64().unwrap_or(0) >= 3);
    assert!(gc_json["reclaimed_bytes"].as_u64().unwrap_or(0) > 0);
    assert!(gc_json["anomaly_files_preserved"].as_u64().unwrap_or(0) >= 3);

    let (lzc_9, lzc_12) = (
        ops_dir.join(format!("{day_9}.lzc")),
        ops_dir.join(format!("{day_12}.lzc")),
    );
    assert!(lzc_9.is_file() && !ops_dir.join(format!("{day_9}.ndjson")).exists());
    assert!(lzc_12.is_file() && !ops_dir.join(format!("{day_12}.ndjson")).exists());
    assert!(fs::metadata(&lzc_9).expect("lzc9").len() < raw_9_bytes);
    assert!(fs::metadata(&lzc_12).expect("lzc12").len() < raw_12_bytes);
    assert!(
        !ops_dir.join(format!("{day_15}.ndjson")).exists()
            && !ops_dir.join(format!("{day_15}.lzc")).exists()
    );
    assert!(git_dir.join(ANOMALY_TRACE_SUBDIR).is_dir());

    let anom_out = run_taxis_secret(repo, &["diagnostics", "anomalies", "--json"], None);
    assert_ok(&anom_out, "diagnostics anomalies --json");
    let anom_json: serde_json::Value = serde_json::from_slice(&anom_out.stdout).expect("anom json");
    let ids: Vec<&str> = anom_json["traces"]
        .as_array()
        .expect("traces")
        .iter()
        .filter_map(|row| row["op_id"].as_str())
        .collect();
    assert!(ids.contains(&"op-anom0") && ids.contains(&"op-pre2d") && ids.contains(&"op-post2"));
    assert!(
        !ids.contains(&"op-exp15"),
        "15d unrelated op must not be pinned"
    );

    let timeline_out = run_taxis_secret(repo, &["diagnostics", "timeline"], None);
    assert_ok(&timeline_out, "diagnostics timeline");
    let timeline_txt = String::from_utf8_lossy(&timeline_out.stdout);
    assert!(timeline_txt.contains("[ANOMALY±3d]") && timeline_txt.contains("[PINNED-CTX]"));

    let op_anom_out = run_taxis_secret(repo, &["op", "--anomalies"], None);
    assert_ok(&op_anom_out, "taxis op --anomalies");
    let op_txt = String::from_utf8_lossy(&op_anom_out.stdout);
    assert!(op_txt.contains("op-anom0") && op_txt.contains("op-pre2d"));

    assert_ok(
        &run_taxis_secret(
            repo,
            &["policy", "log-gc", "set", "--auto", "false"],
            Some(TEST_SECRET_HEX),
        ),
        "disable auto log-gc",
    );
    let skipped_out = run_taxis_secret(repo, &["diagnostics", "gc", "--json"], None);
    assert_ok(&skipped_out, "diagnostics gc disabled");
    let skipped_json: serde_json::Value =
        serde_json::from_slice(&skipped_out.stdout).expect("json");
    assert_eq!(skipped_json["skipped_disabled"], true);

    let forced_out = run_taxis_secret(repo, &["diagnostics", "gc", "--force", "--json"], None);
    assert_ok(&forced_out, "diagnostics gc --force");
    let forced_json: serde_json::Value = serde_json::from_slice(&forced_out.stdout).expect("json");
    assert_eq!(forced_json["skipped_disabled"], false);
}
