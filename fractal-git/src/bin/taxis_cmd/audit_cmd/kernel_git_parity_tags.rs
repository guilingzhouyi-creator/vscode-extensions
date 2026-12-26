//! Module: taxis_cmd::audit_cmd::kernel_git_parity_tags — Live Annotated Tag Differential Verifier
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_git_parity_tags.rs
//! Architecture Role: Verifies live differential Git annotated tag OID parity spanning `commit`,
//!   `tree`, `blob`, and nested `tag` target objects against `git mktag`.
//! Domain Governance Rules: FGT-OBJ-001, FGT-PRF-001.

use std::fmt::Write as _;
use std::path::Path;

use fg_core::models::{GitSignature, ObjectKind, Oid};
use fg_object::GitTag;

use super::git_mktag;
use super::kernel_git_parity_commits::sig_with_tz;

/// Specification for one differential annotated tag parity vector.
pub(super) struct TagSpec<'a> {
    /// Human-readable diagnostic vector description.
    pub(super) label: &'a str,
    /// Tagged object SHA-1 hex string.
    pub(super) target_hex: &'a str,
    /// Tagged object kind (`commit`, `tree`, `blob`, or `tag`).
    pub(super) kind: ObjectKind,
    /// Annotated tag ref name.
    pub(super) tag_name: &'a str,
    /// Tagger identity and timestamp signature.
    pub(super) tagger: GitSignature,
    /// Raw tag annotation body text.
    pub(super) message: &'a str,
}

/// Object ids provisioned in the scratch bare repository as targets for annotated tag vectors.
pub(super) struct TagTargets<'a> {
    /// Target commit object id hex.
    pub(super) commit: &'a str,
    /// Target tree object id hex.
    pub(super) tree: &'a str,
    /// Target blob object id hex.
    pub(super) blob: &'a str,
    /// Nested tag object id hex.
    pub(super) tag: &'a str,
}

/// Verifies 18 annotated tag vectors spanning `commit`, `tree`, `blob`, and nested `tag` targets.
pub(super) fn diff_tag_vectors(
    git_bin: &str,
    git_dir: &Path,
    targets: &TagTargets<'_>,
    violations: &mut Vec<String>,
) -> usize {
    let tagger = sig_with_tz("Parity Tagger", "+0800", 1_700_000_000);
    let target_entries = [
        (ObjectKind::Commit, targets.commit),
        (ObjectKind::Tree, targets.tree),
        (ObjectKind::Blob, targets.blob),
        (ObjectKind::Tag, targets.tag),
    ];
    let messages = [
        "tag message\n",
        "tag message without newline",
        "阶段标签\n",
        "multi line\ntag body\n",
    ];

    let mut count = 0usize;
    let mut first_tag_hex = String::new();
    let mut tag_name = String::with_capacity(24);
    let mut label = String::with_capacity(48);
    for (kind_idx, (kind, target_hex)) in target_entries.iter().enumerate() {
        for (msg_idx, msg) in messages.iter().enumerate() {
            tag_name.clear();
            let _ = write!(&mut tag_name, "v0.{kind_idx}.{msg_idx}");
            label.clear();
            let _ = write!(&mut label, "tag over {} message {msg_idx}", kind.as_str());
            let spec = TagSpec {
                label: &label,
                target_hex,
                kind: *kind,
                tag_name: &tag_name,
                tagger: tagger.clone(),
                message: msg,
            };
            count += 1;
            if let Some(oid) = check_single_tag(git_bin, git_dir, &spec, violations) {
                if first_tag_hex.is_empty() {
                    first_tag_hex = oid;
                }
            }
        }
    }

    count += 1;
    let zoned_spec = TagSpec {
        label: "tag with alternate time zone",
        target_hex: targets.commit,
        kind: ObjectKind::Commit,
        tag_name: "zoned-tag",
        tagger: sig_with_tz("Parity Tagger", "-0800", 1_700_000_200),
        message: "zoned tag message\n",
    };
    let _ = check_single_tag(git_bin, git_dir, &zoned_spec, violations);

    if !first_tag_hex.is_empty() {
        count += 1;
        let nested_spec = TagSpec {
            label: "tag-of-tag parity",
            target_hex: &first_tag_hex,
            kind: ObjectKind::Tag,
            tag_name: "nested-tag",
            tagger: sig_with_tz("Parity Tagger", "+0000", 1_700_000_100),
            message: "nested tag message\n",
        };
        let _ = check_single_tag(git_bin, git_dir, &nested_spec, violations);
    }

    count
}

/// Encodes one annotated tag via `fg_object::GitTag` and compares its OID with `git mktag`.
pub(super) fn check_single_tag(
    git_bin: &str,
    git_dir: &Path,
    spec: &TagSpec<'_>,
    violations: &mut Vec<String>,
) -> Option<String> {
    let Ok(target_oid) = Oid::from_hex(spec.target_hex) else {
        violations.push(format!("FGT-OBJ-001 invalid tag target in {}", spec.label));
        return None;
    };
    let tag = GitTag {
        target_oid,
        target_kind: spec.kind,
        name: spec.tag_name.to_owned(),
        tagger: Some(spec.tagger.clone()),
        message: spec.message.to_owned(),
        signature: None,
    };
    let payload = tag.to_payload();
    let engine_oid = tag.oid().to_hex();
    match git_mktag(git_bin, git_dir, &payload) {
        Ok(git_oid) => {
            if engine_oid != git_oid {
                violations.push(format!(
                    "FGT-OBJ-001 tag parity failure on {}: git {git_oid}, engine {engine_oid}",
                    spec.label
                ));
            }
            Some(git_oid)
        }
        Err(err) => {
            violations.push(format!(
                "FGT-OBJ-001 git mktag failed on {}: {err}",
                spec.label
            ));
            None
        }
    }
}
