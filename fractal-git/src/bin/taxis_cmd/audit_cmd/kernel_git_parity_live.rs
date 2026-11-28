//! Module: taxis_cmd::audit_cmd::kernel_git_parity_live — Live Git Differential Parity Runner
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_git_parity_live.rs
//! Architecture Role: Executes live differential SHA-1 parity comparisons between `fg-object`
//!   and system `git` plumbing commands inside a RAII-guarded scratch bare repository.
//! Domain Governance Rules: FGT-OBJ-001, FGT-ALG-001, FGT-PRF-001.

use std::path::Path;

use fg_object::GitBlob;

use super::{git_hash_object_blob, push_parity_violation, ScratchBareRepo};

/// Executes live differential parity vectors inside a RAII-guarded scratch bare repository.
pub(super) fn run_live_git_differential(git_bin: &str, violations: &mut Vec<String>) -> usize {
    let repo = match ScratchBareRepo::create(git_bin) {
        Ok(repo) => repo,
        Err(err) => {
            violations.push(format!("FGT-OBJ-001 {err}"));
            return 0;
        }
    };
    let git_dir = repo.git_dir();
    diff_blob_vectors(git_bin, git_dir, violations)
}

/// Verifies 14 blob vectors (empty, text, CRLF, UTF-8, NUL-byte, 4 KiB, binary noise) against
/// `git hash-object -w --stdin`.
fn diff_blob_vectors(git_bin: &str, git_dir: &Path, violations: &mut Vec<String>) -> usize {
    let large_line = vec![b'a'; 4096];
    let mut large_with_nl = Vec::with_capacity(4097);
    large_with_nl.extend_from_slice(&large_line);
    large_with_nl.push(b'\n');
    let all_zeros = vec![0u8; 256];
    let mut deterministic_noise = Vec::with_capacity(512);
    for idx in 0..512usize {
        deterministic_noise.push(((idx * 37) % 256) as u8);
    }

    let vectors: [(&str, &[u8]); 14] = [
        ("empty blob", b""),
        ("plain text with newline", b"hello world\n"),
        ("plain text without newline", b"hello world"),
        ("binary payload", &[0x00, 0xff, 0xfe, 0x01, 0x7f]),
        ("carriage return line feed", b"line\r\nline\r\n"),
        ("tab separated columns", b"a\tb\tc\n"),
        ("latin accented text", "École très fréquentée\n".as_bytes()),
        ("emoji text", "阶段完成 🚀\n".as_bytes()),
        ("invalid utf-8 bytes", &[0xff, 0xfe, 0x80, 0x81]),
        ("single newline", b"\n"),
        ("embedded nul byte", &[0x61, 0x00, 0x62]),
        ("four kilobyte line", &large_with_nl),
        ("all zero bytes", &all_zeros),
        ("repeated deterministic noise", &deterministic_noise),
    ];

    let mut scratch = String::with_capacity(128);
    for (label, payload) in vectors {
        let engine_oid = GitBlob::compute_blob_oid(payload).to_hex();
        match git_hash_object_blob(git_bin, git_dir, payload) {
            Ok(git_oid) => {
                if engine_oid != git_oid {
                    push_parity_violation(
                        violations,
                        &mut scratch,
                        format_args!(
                            "FGT-OBJ-001 blob parity failure on {label}: git {git_oid}, engine {engine_oid}"
                        ),
                    );
                }
            }
            Err(err) => {
                push_parity_violation(
                    violations,
                    &mut scratch,
                    format_args!("FGT-OBJ-001 git hash-object failed on {label}: {err}"),
                );
            }
        }
    }
    vectors.len()
}
