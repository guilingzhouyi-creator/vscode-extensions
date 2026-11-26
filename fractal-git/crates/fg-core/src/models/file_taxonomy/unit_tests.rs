//! Unit tests for dual-track `FileTaxonomyPolicy`, sorted static tables, and compiled index.

use crate::models::hygiene_profile::HygieneProfile;

use super::catalog::{
    COMPOUND_EXT_RULES, DEFAULT_EXT_RULES, PREFIX_FILENAME_RULES, SPECIAL_FILENAME_RULES,
};
use super::*;

#[test]
fn static_taxonomy_tables_are_strictly_sorted_for_binary_search() {
    for (name, table) in [
        ("SPECIAL_FILENAME_RULES", SPECIAL_FILENAME_RULES),
        ("PREFIX_FILENAME_RULES", PREFIX_FILENAME_RULES),
        ("COMPOUND_EXT_RULES", COMPOUND_EXT_RULES),
        ("DEFAULT_EXT_RULES", DEFAULT_EXT_RULES),
    ] {
        for pair in table.windows(2) {
            assert!(
                pair[0].key < pair[1].key,
                "{name} must be strictly ascending: '{}' >= '{}'",
                pair[0].key,
                pair[1].key
            );
        }
    }
}

#[test]
fn default_taxonomy_separates_audit_and_projection_treatments() {
    let policy = FileTaxonomyPolicy::default();
    let compiled = policy.compile_index();

    let rust = policy.classify_path("crates/fg-core/src/lib.rs", false);
    assert_eq!(rust.kind, FileArtifactKind::SourceCode);
    assert_eq!(rust.audit_treatment, AuditTreatment::AstDeep);
    assert_eq!(rust.projection_treatment, ProjectionTreatment::Writable);
    assert_eq!(rust.dialect, AnalyzerDialect::Rust);
    assert_eq!(
        compiled.classify_path("crates/fg-core/src/lib.rs", false),
        rust
    );

    let dts = policy.classify_path("types/api.d.ts", false);
    assert_eq!(dts.kind, FileArtifactKind::SourceCode);
    assert_eq!(dts.audit_treatment, AuditTreatment::TextEloc);
    assert!(!dts.enforce_ast_audit);
    assert_eq!(compiled.classify_path("types/api.d.ts", false), dts);

    let env_local = policy.classify_path("config/.env.production", false);
    assert_eq!(env_local.kind, FileArtifactKind::Documentation);
    assert_eq!(env_local.audit_treatment, AuditTreatment::SecretAndConflict);
    assert_eq!(env_local.dialect, AnalyzerDialect::ConfigManifest);
    assert_eq!(
        compiled.classify_path("config/.env.production", false),
        env_local
    );

    let garbage = policy.classify_path("scratch/out.tmp", false);
    assert_eq!(garbage.audit_treatment, AuditTreatment::Exempt);
    assert_eq!(garbage.projection_treatment, ProjectionTreatment::Excluded);
    assert!(!garbage.allow_in_agent_projection);
    assert!(!garbage.allow_commit_in_strict);

    let js_strict = policy.classify_for_hygiene(
        "scripts/legacy.js",
        false,
        HygieneProfile::Strict.default_capabilities(),
    );
    assert!(!js_strict.allow_commit_in_strict);

    let js_standard = policy.classify_for_hygiene(
        "scripts/legacy.js",
        false,
        HygieneProfile::Standard.default_capabilities(),
    );
    assert!(js_standard.allow_commit_in_strict);
    assert_eq!(js_standard.audit_treatment, AuditTreatment::TextEloc);
    assert_eq!(
        js_standard.projection_treatment,
        ProjectionTreatment::Writable
    );
    assert_eq!(
        compiled.classify_for_hygiene(
            "scripts/legacy.js",
            false,
            HygieneProfile::Standard.default_capabilities(),
        ),
        js_standard
    );

    let unknown_relaxed = policy.classify_for_hygiene(
        "assets/shader.wgsl",
        false,
        HygieneProfile::Relaxed.default_capabilities(),
    );
    assert!(unknown_relaxed.allow_commit_in_strict);
    assert_eq!(
        unknown_relaxed.audit_treatment,
        AuditTreatment::SecretAndConflict
    );
}

#[test]
fn arbitrary_extensions_compound_prefixes_and_exact_names_round_trip() {
    let mut policy = FileTaxonomyPolicy {
        strict_reject_unknown_extensions: false,
        overrides: Vec::new(),
    };

    let mut proto =
        FileTaxonomyPolicy::template_rule("proto", FileArtifactKind::SourceCode).expect("proto");
    proto.audit_treatment = AuditTreatment::SecretAndConflict;
    proto.projection_treatment = ProjectionTreatment::SharedReadOnly;
    proto.dialect = AnalyzerDialect::ConfigManifest;
    proto.sync_flags_from_treatments();
    proto.new_file_add_ceiling_tenths = 3000;
    proto.refactor_add_ceiling_tenths = 3500;
    policy.upsert_override(proto).expect("upsert proto");

    let mut custom_exact =
        FileTaxonomyPolicy::template_rule("exact:BUILD.bazel", FileArtifactKind::Documentation)
            .expect("exact");
    custom_exact.projection_treatment = ProjectionTreatment::VirtualOnly;
    custom_exact.sync_flags_from_treatments();
    policy.upsert_override(custom_exact).expect("upsert exact");

    let mut encoded = Vec::new();
    policy.encode_binary(&mut encoded).expect("encode");
    let mut cursor = 0usize;
    let decoded = FileTaxonomyPolicy::decode_binary(&encoded, &mut cursor).expect("decode");
    assert_eq!(cursor, encoded.len());
    assert_eq!(decoded, policy);

    let compiled = decoded.compile_index();
    let proto_resolved = decoded.classify_path("schemas/v1/api.proto", false);
    assert_eq!(
        proto_resolved.audit_treatment,
        AuditTreatment::SecretAndConflict
    );
    assert_eq!(
        proto_resolved.projection_treatment,
        ProjectionTreatment::SharedReadOnly
    );
    assert!(!proto_resolved.allow_in_agent_projection);
    assert_eq!(
        compiled.classify_path("schemas/v1/api.proto", false),
        proto_resolved
    );

    let exact_resolved = decoded.classify_path("services/BUILD.bazel", false);
    assert_eq!(
        exact_resolved.projection_treatment,
        ProjectionTreatment::VirtualOnly
    );
    assert_eq!(
        compiled.classify_path("services/BUILD.bazel", false),
        exact_resolved
    );
}

#[test]
fn compiled_index_matches_policy_across_long_names_dotfiles_prefixes_and_exact_overrides() {
    let mut policy = FileTaxonomyPolicy::default();

    let mut npmrc = FileTaxonomyPolicy::template_rule(".npmrc", FileArtifactKind::Documentation)
        .expect("npmrc");
    npmrc.audit_treatment = AuditTreatment::SecretAndConflict;
    npmrc.projection_treatment = ProjectionTreatment::SharedReadOnly;
    npmrc.sync_flags_from_treatments();
    policy.upsert_override(npmrc).expect("upsert .npmrc");

    let mut env_prefix =
        FileTaxonomyPolicy::template_rule("prefix:.env", FileArtifactKind::InvalidOther)
            .expect("prefix:.env");
    env_prefix.projection_treatment = ProjectionTreatment::Excluded;
    env_prefix.sync_flags_from_treatments();
    policy
        .upsert_override(env_prefix)
        .expect("upsert prefix:.env");

    let mut bare_makefile =
        FileTaxonomyPolicy::template_rule("makefile", FileArtifactKind::Documentation)
            .expect("makefile");
    bare_makefile.projection_treatment = ProjectionTreatment::SharedReadOnly;
    bare_makefile.sync_flags_from_treatments();
    policy
        .upsert_override(bare_makefile)
        .expect("upsert makefile");

    let mut exact_makefile =
        FileTaxonomyPolicy::template_rule("exact:makefile", FileArtifactKind::SourceCode)
            .expect("exact:makefile");
    exact_makefile.projection_treatment = ProjectionTreatment::VirtualOnly;
    exact_makefile.sync_flags_from_treatments();
    policy
        .upsert_override(exact_makefile)
        .expect("upsert exact:makefile");

    let compiled = policy.compile_index();

    // Long filename (>48 bytes) with compound suffix `.d.ts` and non-ASCII stem `.d.ts`
    for path in [
        "types/very_long_module_identifier_exceeding_forty_eight_bytes.d.ts",
        "types/模块接口定义名称.D.TS",
    ] {
        let p = policy.classify_path(path, false);
        let c = compiled.classify_path(path, false);
        assert_eq!(c, p, "parity mismatch on {path}");
        assert_eq!(p.kind, FileArtifactKind::SourceCode);
        assert_eq!(p.audit_treatment, AuditTreatment::TextEloc);
        assert_eq!(p.dialect, AnalyzerDialect::TypeScript);
    }

    // Long filename (>48 bytes) matching prefix override `prefix:.env` over built-in `prefix:.env.`
    for path in [
        "config/.env.local",
        "config/.ENV.very_long_production_environment_configuration_over_48_bytes",
    ] {
        let p = policy.classify_path(path, false);
        let c = compiled.classify_path(path, false);
        assert_eq!(c, p, "parity mismatch on {path}");
        assert_eq!(p.projection_treatment, ProjectionTreatment::Excluded);
        assert!(p.has_explicit_override);
    }

    // Custom `.npmrc` matches both exact dotfile and suffix `.npmrc`
    for path in [".npmrc", "pkg/custom.npmrc"] {
        let p = policy.classify_path(path, false);
        let c = compiled.classify_path(path, false);
        assert_eq!(c, p, "parity mismatch on {path}");
        assert_eq!(p.projection_treatment, ProjectionTreatment::SharedReadOnly);
        assert!(p.has_explicit_override);
    }

    // `exact:makefile` always beats bare `makefile` in both policy and compiled index
    let p_make = policy.classify_path("build/Makefile", false);
    let c_make = compiled.classify_path("build/Makefile", false);
    assert_eq!(c_make, p_make);
    assert_eq!(p_make.kind, FileArtifactKind::SourceCode);
    assert_eq!(
        p_make.projection_treatment,
        ProjectionTreatment::VirtualOnly
    );
}

#[test]
fn hygiene_modulation_populates_js_eloc_bounds_and_masks_density_guard() {
    let policy = FileTaxonomyPolicy::default();
    let compiled = policy.compile_index();
    let std_caps = HygieneProfile::Standard.default_capabilities();

    let js = policy.classify_for_hygiene("web/app.mjs", false, std_caps);
    assert_eq!(
        compiled.classify_for_hygiene("web/app.mjs", false, std_caps),
        js
    );
    assert_eq!(js.audit_treatment, AuditTreatment::TextEloc);
    assert_eq!(js.new_file_add_ceiling_tenths, 2400);
    assert_eq!(js.existing_add_ceiling_tenths, 1800);
    assert_eq!(js.refactor_add_ceiling_tenths, 2600);
    assert_eq!(js.file_del_ceiling_tenths, 1200);
    assert_eq!(js.batch_add_weight_bps, BASIS_POINTS_ONE);
    assert!(!js.min_batch_turnover_exempt);
    assert!(!js.enforce_density_guard);

    let rs_std = policy.classify_for_hygiene("src/main.rs", false, std_caps);
    assert!(!rs_std.enforce_density_guard);

    let rs_strict = policy.classify_for_hygiene(
        "src/main.rs",
        false,
        HygieneProfile::Strict.default_capabilities(),
    );
    assert!(rs_strict.enforce_density_guard);

    // ExtensionRule::validate rejects floor > new_file ceiling when new_file ceiling > 0
    let mut bad_rule =
        FileTaxonomyPolicy::template_rule(".zig", FileArtifactKind::SourceCode).expect("zig");
    bad_rule.file_add_floor_tenths = 200;
    bad_rule.new_file_add_ceiling_tenths = 100;
    bad_rule.existing_add_ceiling_tenths = 300;
    bad_rule.refactor_add_ceiling_tenths = 400;
    assert!(bad_rule.validate().is_err());
}
