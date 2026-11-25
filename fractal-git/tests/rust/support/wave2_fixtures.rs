//! Module: support::wave2_fixtures — Shared Wave 2 Adversarial Test Helpers
//! File Path: tests/rust/support/wave2_fixtures.rs
//! Architecture Role: Provides daemon spawn/IPC helpers, Strict cascade helpers, evidence JSON
//!   builders, and raw ODB tree injection helpers for `test_kernel_strict_wave2*` suites.

#![allow(dead_code)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use fg_core::models::{current_unix_seconds, AuthoritySecret};
use flate2::write::ZlibEncoder;
use flate2::Compression;
use fractal_git::server::{IpcDaemonReceipt, IpcMessage};
use fractal_git::IpcCodec;
use sha1::{Digest, Sha1};

use crate::branch_test_fixtures::{cascade_checkout, compliant_kernel_msg, TEST_AUTHORITY_HEX};
use crate::cli_harness::run_taxis_ok;

/// RAII child guard ensuring daemon test processes are reaped on drop.
pub struct DaemonChildGuard(Child);

impl Drop for DaemonChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Spawns `taxis daemon start --json` in `repo` and waits for its endpoint announcement.
pub fn spawn_test_daemon(repo: &Path) -> DaemonChildGuard {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(repo)
        .args(["daemon", "start", "--json", "--max-lifetime-ms", "30000"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn taxis daemon");
    let stdout = child.stdout.take().expect("daemon stdout");
    let mut reader = BufReader::new(stdout);
    let mut buf = String::new();
    for _ in 0..32 {
        let mut line = String::new();
        if reader.read_line(&mut line).expect("read discovery") == 0 {
            break;
        }
        buf.push_str(&line);
        if buf.trim_end().ends_with('}') && serde_json::from_str::<serde_json::Value>(&buf).is_ok()
        {
            break;
        }
    }
    let meta: serde_json::Value = serde_json::from_str(&buf).expect("parse daemon discovery");
    assert!(
        meta["endpoint"].as_str().is_some(),
        "missing endpoint: {buf}"
    );
    DaemonChildGuard(child)
}

/// Sends one authenticated IPC frame over TCP or UDS to the repository daemon.
pub fn send_test_ipc(repo: &Path, msg: &IpcMessage) -> IpcDaemonReceipt {
    let meta_raw = fs::read(repo.join(".taxis/daemon.json")).expect("read daemon.json");
    let meta: serde_json::Value = serde_json::from_slice(&meta_raw).expect("parse daemon.json");
    let transport = meta["transport"].as_str().expect("transport");
    let endpoint = meta["endpoint"].as_str().expect("endpoint");
    let token = meta["token_hex"].as_str().expect("token").to_owned();
    let auth = IpcCodec::encode(&IpcMessage::HelloAuth { token }).expect("encode auth");
    let req = IpcCodec::encode(msg).expect("encode req");
    let mut buf = Vec::new();
    if transport == "tcp" {
        let mut s = TcpStream::connect(endpoint).expect("connect tcp");
        s.write_all(&auth).expect("write auth");
        s.write_all(&req).expect("write req");
        s.flush().expect("flush");
        let _ = s.shutdown(std::net::Shutdown::Write);
        s.read_to_end(&mut buf).expect("read resp");
    } else {
        #[cfg(unix)]
        {
            let mut s = std::os::unix::net::UnixStream::connect(endpoint).expect("connect uds");
            s.write_all(&auth).expect("write auth");
            s.write_all(&req).expect("write req");
            s.flush().expect("flush");
            let _ = s.shutdown(std::net::Shutdown::Write);
            s.read_to_end(&mut buf).expect("read resp");
        }
    }
    let (decoded, _) = IpcCodec::decode(&buf)
        .expect("decode ipc")
        .expect("complete ipc frame");
    match decoded {
        IpcMessage::DaemonReceipt { receipt } => receipt,
        other => panic!("unexpected IPC reply: {other:?}"),
    }
}

/// Builds a synthetic token shape dynamically so test sources never embed literal prefixes.
pub fn synthetic_secret_line() -> String {
    ["ghp", "_0123456789abcdef0123456789abcdef0123"].concat()
}

/// Issues a short-lived HMAC-SM3 operator authority token from `TEST_AUTHORITY_HEX`.
pub fn issue_operator_token() -> String {
    let secret = AuthoritySecret::from_hex(TEST_AUTHORITY_HEX).expect("valid test secret");
    secret
        .issue("operator", 3600, current_unix_seconds())
        .expect("issue operator token")
}

/// Walks the 5-tier Strict hierarchy (`main -> integration -> cell/fractal-git -> card/<card>`).
pub fn cascade_to_card(repo: &Path, card: &str) -> String {
    cascade_checkout(repo, "integration", "integration");
    cascade_checkout(repo, "fractal-git", "cell/fractal-git/main");
    let card_short = format!("cell/fractal-git/card/{card}/main");
    cascade_checkout(repo, card, &card_short);
    card_short
}

/// Writes `rel`, stages it, and creates a kernel-compliant commit returning HEAD OID hex.
pub fn commit_on_current_branch(
    repo: &Path,
    rel_and_body: (&str, &str),
    msg_spec: (&str, &str),
) -> String {
    let (rel, body) = rel_and_body;
    let (subject, symbol) = msg_spec;
    let full = repo.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("mkdir parent");
    }
    fs::write(&full, body).expect("write file");
    run_taxis_ok(repo, &["add", rel]);
    let msg = compliant_kernel_msg(subject, symbol);
    run_taxis_ok(repo, &["commit", "-m", &msg]);
    run_taxis_ok(repo, &["rev-parse", "HEAD"])
}

/// Builds schema-valid `AnalysisEvidence` v1 JSON omitting `measurements.tenDimensions`.
pub fn make_evidence_without_ten_dims(tree_oid: &str, review_id: &str) -> serde_json::Value {
    let sm3_dummy = "ab".repeat(32);
    let dig = serde_json::json!({ "algorithm": "sm3", "value": sm3_dummy });
    let prov = serde_json::json!({ "source": "analysis", "sampleIds": [review_id] });
    serde_json::json!({
        "schemaVersion": 1,
        "kind": "analysis-evidence",
        "binding": {
            "reviewId": review_id,
            "operationId": "op-wave2",
            "snapshot": {
                "repositoryId": "wave2-repo",
                "tree": { "algorithm": "git-sha1", "value": tree_oid },
                "manifestDigest": dig
            },
            "baseline": { "strategy": "initial", "parents": [] },
            "policyDigest": dig,
            "configurationDigest": dig,
            "requiredCapabilitiesDigest": dig
        },
        "engines": [{ "id": "auto-refactor-praxis", "version": "0.4.0", "configurationDigest": dig }],
        "execution": {
            "schemaVersion": 1,
            "reviewId": review_id,
            "status": "complete",
            "coverage": [{
                "analyzer": "auto-refactor-praxis",
                "capability": "deep-semantic-audit",
                "language": "multi",
                "required": true,
                "status": "executed",
                "policyAllowsNotApplicable": false
            }],
            "tracks": { "fast": "complete", "deep": "complete" },
            "failures": []
        },
        "diagnostics": [],
        "measurements": {
            "qualityDelta": { "status": "measured", "value": 92.0, "provenance": prov },
            "generalization": { "status": "measured", "value": 91.0, "provenance": prov },
            "tests": { "status": "unmeasured", "reason": "static test fixture" },
            "mutations": { "status": "unmeasured", "reason": "static test fixture" },
            "performanceMs": { "status": "measured", "value": 8.0, "provenance": prov }
        },
        "timing": { "queueMs": 0.0, "elapsedMs": 8.0, "outputTruncated": false, "budgetExhausted": false }
    })
}

/// Writes a raw loose tree object containing an arbitrary path entry name into `.taxis/objects`.
pub fn write_raw_tree_with_traversal(repo: &Path, blob_hex: &str, entry_name: &str) -> String {
    let mut oid_bytes = [0u8; 20];
    for i in 0..20 {
        oid_bytes[i] = u8::from_str_radix(&blob_hex[i * 2..i * 2 + 2], 16).expect("blob hex");
    }
    let mut tree_body = Vec::new();
    tree_body.extend_from_slice(b"100644 ");
    tree_body.extend_from_slice(entry_name.as_bytes());
    tree_body.push(0);
    tree_body.extend_from_slice(&oid_bytes);

    let mut framed = format!("tree {}\0", tree_body.len()).into_bytes();
    framed.extend_from_slice(&tree_body);

    let mut hasher = Sha1::new();
    hasher.update(&framed);
    let digest: [u8; 20] = hasher.finalize().into();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let (shard, tail) = hex.split_at(2);

    let obj_dir = repo.join(".taxis/objects").join(shard);
    fs::create_dir_all(&obj_dir).expect("mkdir object shard");
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&framed).expect("compress tree");
    let compressed = enc.finish().expect("finish zlib");
    fs::write(obj_dir.join(tail), compressed).expect("write raw tree object");
    hex
}
