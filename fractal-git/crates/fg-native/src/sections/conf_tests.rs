//! Module: fg-native — CONF Section Unit Tests
//! File Path: crates/fg-native/src/sections/conf_tests.rs
//! Architecture Role: Unit test suite for `ConfSection` binary codec, key normalization,
//!   multi-valued configuration entries, and literal/wildcard unsetting.
//! Dependencies & Triggers: Mounted via `#[cfg(test)] mod conf_tests` inside `sections/conf.rs`.
//! Responsibilities: Verify sorted binary round-trips, case normalization, and unset semantics.
//! Exit Semantics & Design Rationale: Separated from `conf.rs` to keep codec ELOC compact.

use super::{parse_dotted_key, ConfSection};

#[test]
fn dotted_key_parsing_normalizes_section_and_name() {
    let (sec, sub, name) = parse_dotted_key("Core.FileMode").expect("two-part key");
    assert_eq!(sec, "core");
    assert_eq!(sub, None);
    assert_eq!(name, "filemode");

    let (sec, sub, name) =
        parse_dotted_key("Remote.Origin.Prod.Url").expect("three-part key with dot");
    assert_eq!(sec, "remote");
    assert_eq!(sub.as_deref(), Some("Origin.Prod"));
    assert_eq!(name, "url");

    assert!(parse_dotted_key("nodot").is_err());
    assert!(parse_dotted_key(".leading").is_err());
    assert!(parse_dotted_key("trailing.").is_err());
}

#[test]
fn conf_section_round_trips_and_preserves_multi_values() {
    let mut conf = ConfSection::new();
    conf.set("conflict", None, "mode", "agent-algebraic")
        .expect("set conflict.mode");
    conf.add(
        "remote",
        Some("origin"),
        "fetch",
        "+refs/heads/*:refs/remotes/origin/*",
    )
    .expect("add fetch 1");
    conf.add(
        "remote",
        Some("origin"),
        "fetch",
        "+refs/tags/*:refs/tags/*",
    )
    .expect("add fetch 2");
    conf.set("user", None, "name", "Alice")
        .expect("set user.name");

    let encoded = conf.encode().expect("encode");
    let decoded = ConfSection::decode(&encoded).expect("decode");
    assert_eq!(decoded, conf);
    assert_eq!(
        decoded.get("CONFLICT", None, "MODE"),
        Some("agent-algebraic")
    );
    assert_eq!(
        decoded.get_all("remote", Some("origin"), "fetch"),
        vec![
            "+refs/heads/*:refs/remotes/origin/*",
            "+refs/tags/*:refs/tags/*"
        ]
    );
    assert_eq!(
        decoded.get("remote", Some("origin"), "fetch"),
        Some("+refs/tags/*:refs/tags/*")
    );
}

#[test]
fn unset_supports_literal_and_all_removals() {
    let mut conf = ConfSection::new();
    conf.add("remote", Some("origin"), "url", "a")
        .expect("add a");
    conf.add("remote", Some("origin"), "url", "b")
        .expect("add b");
    assert_eq!(conf.unset("remote", Some("origin"), "url", Some("a")), 1);
    assert_eq!(conf.get_all("remote", Some("origin"), "url"), vec!["b"]);
    assert_eq!(conf.unset("remote", Some("origin"), "url", None), 1);
    assert!(conf.get("remote", Some("origin"), "url").is_none());
}
