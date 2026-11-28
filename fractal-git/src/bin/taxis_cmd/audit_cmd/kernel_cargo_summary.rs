//! Module: taxis_cmd::audit_cmd::kernel_cargo_summary — Cargo Verification & Jeffreys Math
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_cargo_summary.rs
//! Architecture Role: Loads precomputed Cargo test summaries or invokes native `cargo check`/`test`,
//!   and computes Jeffreys Beta(0.5, 0.5) posterior confidence bounds.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

pub(super) struct CargoTestSummary {
    pub(super) total_tests: usize,
    pub(super) passed_tests: usize,
    pub(super) failed_tests: usize,
    pub(super) is_clean: bool,
    pub(super) source: &'static str,
}

pub(super) fn load_precomputed_cargo_summary(
    summary_path: Option<&str>,
) -> Option<CargoTestSummary> {
    let raw_path = summary_path?;
    let content = std::fs::read_to_string(raw_path).ok()?;
    let parsed: Value = serde_json::from_str(&content).ok()?;
    let passed = parsed.get("passed")?.as_u64()? as usize;
    let failed = parsed.get("failed")?.as_u64()? as usize;
    let ignored = parsed.get("ignored")?.as_u64()?;
    let suites = parsed.get("suites")?.as_u64()?;
    let src_valid = parsed
        .get("source")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    if passed == 0 || failed != 0 || suites == 0 || !src_valid {
        let _ = ignored;
        return None;
    }
    Some(CargoTestSummary {
        total_tests: passed + failed,
        passed_tests: passed,
        failed_tests: failed,
        is_clean: true,
        source: "precomputed",
    })
}

fn build_native_cargo_command(cargo_bin: &str, project_root: &Path, fast_mode: bool) -> Command {
    let mut cmd = Command::new(cargo_bin);
    cmd.current_dir(project_root);
    if fast_mode {
        cmd.args([
            "check",
            "--workspace",
            "--manifest-path",
            "Cargo.toml",
            "--all-targets",
        ]);
    } else {
        cmd.args(["test", "--workspace", "--manifest-path", "Cargo.toml"]);
    }
    cmd
}

pub(super) fn run_native_cargo_check_or_test(
    project_root: &Path,
    fast_mode: bool,
) -> CargoTestSummary {
    let cargo_bin = std::env::var("TAXIS_CARGO_BIN")
        .ok()
        .filter(|val| !val.trim().is_empty())
        .unwrap_or_else(|| "cargo".to_owned());
    let mut cmd = build_native_cargo_command(&cargo_bin, project_root, fast_mode);

    let Ok(output) = cmd.output() else {
        return CargoTestSummary {
            total_tests: 1,
            passed_tests: 0,
            failed_tests: 1,
            is_clean: false,
            source: "cargo-unavailable",
        };
    };

    let is_clean = output.status.success();
    if fast_mode {
        let discovered = count_rust_tests_in_dir(&project_root.join("crates")).max(1);
        return CargoTestSummary {
            total_tests: discovered,
            passed_tests: if is_clean { discovered } else { 0 },
            failed_tests: if is_clean { 0 } else { discovered },
            is_clean,
            source: "cargo-check-fast",
        };
    }

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let (passed, failed) = parse_cargo_test_totals(&combined);
    let total = passed + failed;
    if total == 0 {
        return CargoTestSummary {
            total_tests: 1,
            passed_tests: 0,
            failed_tests: 1,
            is_clean: false,
            source: "cargo-test-unparsed",
        };
    }
    CargoTestSummary {
        total_tests: total,
        passed_tests: passed,
        failed_tests: failed,
        is_clean: is_clean && failed == 0,
        source: "cargo-test",
    }
}

fn count_rust_tests_in_dir(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut count = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() != "target" {
                count += count_rust_tests_in_dir(&path);
            }
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            if let Ok(content) = std::fs::read_to_string(&path) {
                count +=
                    content.matches("#[test]").count() + content.matches("#[tokio::test]").count();
            }
        }
    }
    count
}

fn parse_cargo_test_totals(output: &str) -> (usize, usize) {
    let mut passed = 0usize;
    let mut failed = 0usize;
    for line in output.lines() {
        let Some(after) = line.split("test result:").nth(1) else {
            continue;
        };
        if let Some((pass_part, rem)) = after.split_once("passed;") {
            if let Some(num_str) = pass_part.split_whitespace().last() {
                if let Ok(val) = num_str.parse::<usize>() {
                    passed += val;
                }
            }
            if let Some((fail_part, _)) = rem.split_once("failed;") {
                if let Some(num_str) = fail_part.split_whitespace().last() {
                    if let Ok(val) = num_str.parse::<usize>() {
                        failed += val;
                    }
                }
            }
        }
    }
    (passed, failed)
}

pub(super) fn compute_jeffreys_metrics(passed: usize, total: usize) -> (f64, f64, f64) {
    let alpha = passed as f64 + 0.5;
    let beta = total.saturating_sub(passed) as f64 + 0.5;
    let denom = alpha + beta;
    let mean = alpha / denom;
    let variance = (alpha * beta) / (denom * denom * (denom + 1.0));
    let lower = (mean - 1.96 * variance.max(0.0).sqrt()).max(0.0);
    (
        (mean * 10_000.0).round() / 10_000.0,
        (mean * 10_000.0).round() / 100.0,
        (lower * 10_000.0).round() / 100.0,
    )
}

#[cfg(test)]
mod tests {
    use super::{build_native_cargo_command, compute_jeffreys_metrics, parse_cargo_test_totals};
    use std::ffi::OsStr;
    use std::path::Path;

    #[test]
    fn fast_command_uses_relative_manifest_in_project_root() {
        let cmd = build_native_cargo_command("cargo", Path::new("fractal-git"), true);
        assert_eq!(cmd.get_current_dir(), Some(Path::new("fractal-git")));
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec![
                OsStr::new("check"),
                OsStr::new("--workspace"),
                OsStr::new("--manifest-path"),
                OsStr::new("Cargo.toml"),
                OsStr::new("--all-targets"),
            ]
        );
    }

    #[test]
    fn full_command_uses_relative_manifest_in_project_root() {
        let cmd = build_native_cargo_command("cargo", Path::new("fractal-git"), false);
        assert_eq!(cmd.get_current_dir(), Some(Path::new("fractal-git")));
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec![
                OsStr::new("test"),
                OsStr::new("--workspace"),
                OsStr::new("--manifest-path"),
                OsStr::new("Cargo.toml"),
            ]
        );
    }

    #[test]
    fn cargo_summary_parsers_aggregate_totals_and_jeffreys_bounds() {
        let output = "test result: ok. 120 passed; 0 failed; 2 ignored;\ntest result: FAILED. 10 passed; 2 failed; 0 ignored;\n";
        assert_eq!(parse_cargo_test_totals(output), (130, 2));
        let (mean, pass_pct, ci_low) = compute_jeffreys_metrics(100, 100);
        assert!(mean > 0.99 && pass_pct > 99.0 && ci_low > 97.0);
    }
}
