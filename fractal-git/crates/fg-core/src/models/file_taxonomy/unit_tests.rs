//! Unit tests for `FileTaxonomyPolicy` classification and binary vault wire round-trip.

use super::*;

#[test]
fn default_taxonomy_separates_source_docs_locks_garbage_and_js() {
    let policy = FileTaxonomyPolicy::default();

    let rust = policy.classify_path("crates/fg-core/src/lib.rs", false);
    assert_eq!(rust.kind, FileArtifactKind::SourceCode);
    assert!(rust.enforce_ast_audit);
    assert!(rust.allow_commit_in_strict);

    let ts = policy.classify_path("ts/client/praxis-client.ts", false);
    assert_eq!(ts.kind, FileArtifactKind::SourceCode);
    assert!(ts.enforce_ast_audit);

    let doc = policy.classify_path("docs/ARCHITECTURE.md", false);
    assert_eq!(doc.kind, FileArtifactKind::Documentation);
    assert!(!doc.enforce_ast_audit);
    assert!(doc.min_batch_turnover_exempt);
    assert_eq!(doc.projection_weight_bps, 5_000);

    let lock = policy.classify_path("Cargo.lock", false);
    assert_eq!(lock.kind, FileArtifactKind::InvalidOther);
    assert!(lock.allow_commit_in_strict);
    assert_eq!(lock.max_file_bytes, 2 * 1024 * 1024);

    let js = policy.classify_path("scripts/legacy.js", false);
    assert_eq!(js.kind, FileArtifactKind::InvalidOther);
    assert!(!js.enforce_ast_audit);
    assert!(!js.allow_commit_in_strict);

    let garbage = policy.classify_path("scratch/out.tmp", false);
    assert_eq!(garbage.kind, FileArtifactKind::InvalidOther);
    assert!(!garbage.allow_in_agent_projection);
    assert!(!garbage.allow_commit_in_strict);

    let unknown = policy.classify_path("data/model.xyz", false);
    assert_eq!(unknown.kind, FileArtifactKind::InvalidOther);
    assert!(!unknown.matched_known);
    assert!(!unknown.allow_commit_in_strict);

    let spoofed = policy.classify_path("crates/fake.rs", true);
    assert_eq!(spoofed.kind, FileArtifactKind::InvalidOther);
    assert!(!spoofed.allow_commit_in_strict);
}

#[test]
fn binary_round_trip_preserves_overrides_and_rejects_corruption() {
    let mut policy = FileTaxonomyPolicy {
        strict_reject_unknown_extensions: false,
        overrides: Vec::new(),
    };
    let mut proto =
        FileTaxonomyPolicy::template_rule("proto", FileArtifactKind::SourceCode).expect("proto");
    proto.enforce_ast_audit = false;
    proto.new_file_add_ceiling_tenths = 3000;
    proto.refactor_add_ceiling_tenths = 3500;
    policy.upsert_override(proto.clone()).expect("upsert proto");

    let mut js_rule =
        FileTaxonomyPolicy::template_rule(".js", FileArtifactKind::InvalidOther).expect("js");
    js_rule.allow_commit_in_strict = true;
    js_rule.max_file_bytes = 128 * 1024;
    policy.upsert_override(js_rule).expect("upsert js");

    let mut encoded = Vec::new();
    policy.encode_binary(&mut encoded).expect("encode");
    let mut cursor = 0usize;
    let decoded = FileTaxonomyPolicy::decode_binary(&encoded, &mut cursor).expect("decode");
    assert_eq!(cursor, encoded.len());
    assert_eq!(decoded, policy);

    let classified = decoded.classify_path("schemas/v1/api.proto", false);
    assert_eq!(classified.kind, FileArtifactKind::SourceCode);
    assert_eq!(classified.new_file_add_ceiling_tenths, 3000);
    assert!(!classified.enforce_ast_audit);

    let js_classified = decoded.classify_path("scripts/tool.js", false);
    assert!(js_classified.allow_commit_in_strict);
    assert_eq!(js_classified.max_file_bytes, 128 * 1024);

    let removed = policy.remove_override(".proto").expect("remove proto");
    assert!(removed);
    assert_eq!(policy.overrides.len(), 1);
}
