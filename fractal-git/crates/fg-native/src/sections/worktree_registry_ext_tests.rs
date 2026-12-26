//! Extended WKTR metadata round-trip and exclude-matching tests.

use fg_core::models::ProjectionTier;

use super::{WktrSection, WorktreeRecord};

fn sparse_ext(path: &str, scopes: &[&str]) -> WorktreeRecord {
    WorktreeRecord::sparse(path, scopes.iter().map(|s| (*s).to_owned()).collect())
}

#[test]
fn extended_metadata_round_trips_and_non_extended_bytes_decode_safely() {
    let mut registry = WktrSection::new();
    registry.upsert(WorktreeRecord::full("")).expect("full");

    let mut child = sparse_ext("agents/card-1", &["crates/fg-core", "docs/"]);
    child.fractal_ref = Some("fractal/cell/gate/card/arch".to_owned());
    child.projection_tier = Some(ProjectionTier::AgentCard);
    child.exclude_patterns = vec!["crates/fg-core/secret".to_owned(), "*.tmp".to_owned()];
    child.writable_file_count = 42;
    child.materialized_file_count = 38;
    child.materialized_bytes = 98_304;
    registry.upsert(child).expect("child");

    let mut second = sparse_ext("agents/sub-1", &["crates/fg-core/src"]);
    second.materialized_file_count = 12;
    second.materialized_bytes = 10_000;
    registry.upsert(second).expect("second");

    let encoded = registry.encode().expect("encode ext");
    let decoded = WktrSection::decode(&encoded).expect("decode ext");
    assert_eq!(decoded, registry);
    assert_eq!(decoded.total_materialized_files(), 50);
    assert_eq!(decoded.total_materialized_bytes(), 108_304);

    let found = decoded
        .find_by_fractal_ref("fractal/cell/gate/card/arch")
        .expect("find by fractal_ref");
    assert_eq!(found.projection_tier, Some(ProjectionTier::AgentCard));
    assert!(found.permits("crates/fg-core/src/lib.rs"));
    assert!(!found.permits("crates/fg-core/secret/key.rs"));
    assert!(!found.permits("crates/fg-core/scratch.tmp"));
    assert!(!found.permits("crates/fg-core-evil/src/lib.rs"));

    let scope = found.to_projection_scope();
    assert!(scope.admits("crates/fg-core/src/lib.rs"));
    assert!(!scope.admits("crates/fg-core/secret/key.rs"));

    let baseline_rec = sparse_ext("baseline-slot", &["src/"]);
    let mut baseline_sec = WktrSection::new();
    baseline_sec.upsert(baseline_rec).expect("baseline");
    let raw_baseline = baseline_sec.encode().expect("encode baseline");
    let decoded_baseline = WktrSection::decode(&raw_baseline).expect("decode baseline");
    let first = decoded_baseline.get("baseline-slot").expect("slot");
    assert_eq!(first.fractal_ref, None);
    assert_eq!(first.projection_tier, None);
    assert!(first.exclude_patterns.is_empty());
    assert_eq!(first.materialized_file_count, 0);
    assert!(!first.locked);
    assert_eq!(first.lock_reason, None);
}

#[test]
fn v2_lock_metadata_round_trips_and_supports_remove() {
    let mut registry = WktrSection::new();
    let mut bare_lock = sparse_ext("agents/locked-plain", &["src/"]);
    bare_lock.locked = true;
    registry.upsert(bare_lock).expect("insert plain lock");

    let mut reasoned_lock = sparse_ext("agents/locked-reason", &["docs/"]);
    reasoned_lock.locked = true;
    reasoned_lock.lock_reason = Some("pinned during release cut".to_owned());
    reasoned_lock.materialized_file_count = 3;
    registry
        .upsert(reasoned_lock)
        .expect("insert reasoned lock");

    let unlocked = sparse_ext("agents/unlocked", &["tests/"]);
    registry.upsert(unlocked).expect("insert unlocked");

    let encoded = registry.encode().expect("encode v2 wktr");
    let mut decoded = WktrSection::decode(&encoded).expect("decode v2 wktr");
    assert_eq!(decoded, registry);

    let rec_a = decoded.get("agents/locked-plain").expect("plain");
    assert!(rec_a.locked);
    assert_eq!(rec_a.lock_reason, None);

    let rec_b = decoded.get("agents/locked-reason").expect("reasoned");
    assert!(rec_b.locked);
    assert_eq!(
        rec_b.lock_reason.as_deref(),
        Some("pinned during release cut")
    );

    let rec_c = decoded.get("agents/unlocked").expect("unlocked");
    assert!(!rec_c.locked);
    assert_eq!(rec_c.lock_reason, None);

    let mut invalid = sparse_ext("agents/bad-lock", &["src/"]);
    invalid.lock_reason = Some("orphan reason".to_owned());
    assert!(registry.upsert(invalid).is_err());

    let removed = decoded.remove("agents/locked-plain");
    assert!(removed.is_some());
    assert!(decoded.get("agents/locked-plain").is_none());
    assert_eq!(decoded.len(), 2);
}
