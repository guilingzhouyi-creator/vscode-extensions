//! Module: taxis_cmd::gate_slice_ledger — Dual Admission Ledger Tail Reader
//! File Path: src/bin/taxis_cmd/gate_slice_ledger.rs
//! Architecture Role: Bounded tail reader and parser for Taxis and auto-refactor NDJSON ledgers.
//! Domain Governance Rules: FGT-GAT-001, FGT-PRF-001.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use fg_gate::diff_bounds::{AdmissionSample, ADMISSION_TURNOVER_FLOOR};

/// Maximum trailing bytes read from each admission ledger NDJSON file (64 KiB).
const MAX_LEDGER_TAIL_BYTES: u64 = 65_536;

/// Reads recent Jeffreys admission samples across both Taxis and auto-refactor NDJSON ledgers.
pub(super) fn load_dual_ledger_samples(git_dir: &Path, work_root: &Path) -> Vec<AdmissionSample> {
    let mut samples = Vec::new();
    let taxis_work_ledger = work_root.join(".taxis/telemetry/admission_ledger.ndjson");
    let git_dir_ledger = git_dir.join("telemetry/admission_ledger.ndjson");
    let ar_root_ledger = work_root.join(".auto-refactor-cache/admission-turnover-ledger.ndjson");
    let ar_sub_ledger =
        work_root.join("auto-refactor/.auto-refactor-cache/admission-turnover-ledger.ndjson");

    let mut seen = BTreeSet::new();
    let candidates = [
        taxis_work_ledger,
        git_dir_ledger,
        ar_root_ledger,
        ar_sub_ledger,
    ];
    for ledger_path in &candidates {
        let dedup_key = canonical_or_self(ledger_path);
        if seen.insert(dedup_key) {
            append_ledger_samples_from_file(ledger_path, &mut samples);
        }
    }
    samples
}

fn canonical_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Reads the bounded trailing window (up to 64 KiB) of one NDJSON ledger file.
fn append_ledger_samples_from_file(ledger_path: &Path, samples: &mut Vec<AdmissionSample>) {
    let Ok(mut file) = File::open(ledger_path) else {
        return;
    };
    let Ok(metadata) = file.metadata() else {
        return;
    };
    let file_len = metadata.len();
    let truncated_head = file_len > MAX_LEDGER_TAIL_BYTES;
    if truncated_head
        && file
            .seek(SeekFrom::End(-(MAX_LEDGER_TAIL_BYTES as i64)))
            .is_err()
    {
        return;
    }
    let cap = file_len.min(MAX_LEDGER_TAIL_BYTES) as usize;
    let mut raw_bytes = Vec::with_capacity(cap);
    if file.read_to_end(&mut raw_bytes).is_err() {
        return;
    }
    let slice = if truncated_head {
        match raw_bytes.iter().position(|&byte| byte == b'\n') {
            Some(pos) => &raw_bytes[pos + 1..],
            None => &[],
        }
    } else {
        &raw_bytes[..]
    };
    let content = String::from_utf8_lossy(slice);
    for ledger_line in content.lines() {
        let trimmed = ledger_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(sample) = parse_ledger_sample_line(trimmed) {
            samples.push(sample);
        }
    }
}

/// Parses one JSONL record supporting both `taxis` and `auto-refactor` ledger schemas.
pub(super) fn parse_ledger_sample_line(trimmed_json: &str) -> Option<AdmissionSample> {
    let value: serde_json::Value = serde_json::from_str(trimmed_json).ok()?;
    let turnover = value
        .get("turnover")
        .and_then(|num| num.as_f64())
        .or_else(|| {
            value
                .get("netSemanticTurnover")
                .and_then(|num| num.as_f64())
        })?;
    if !turnover.is_finite() {
        return None;
    }
    let passed = value
        .get("passed")
        .and_then(|flag| flag.as_bool())
        .or_else(|| value.get("gatePassed").and_then(|flag| flag.as_bool()))
        .or_else(|| {
            value
                .get("verdict")
                .and_then(|verdict| verdict.as_str())
                .map(|verdict| verdict == "ADMITTED")
        })
        .unwrap_or(turnover >= ADMISSION_TURNOVER_FLOOR);
    Some(AdmissionSample::new(turnover, passed))
}
