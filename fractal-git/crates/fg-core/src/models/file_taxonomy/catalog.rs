//! Module: fg-core::models::file_taxonomy::catalog — Strictly Sorted Built-In Taxonomy Catalog
//! File Path: crates/fg-core/src/models/file_taxonomy/catalog.rs
//! Architecture Role: Compile-time strictly ASCII-sorted taxonomy defaults enabling O(log K)
//!   zero-allocation binary search across exact filenames, prefixes, compound extensions, and extensions.

use super::{
    AnalyzerDialect, AuditTreatment, FileArtifactKind, ProjectionTreatment, ResolvedFilePolicy,
    BASIS_POINTS_ONE,
};

#[derive(Clone, Copy)]
pub(super) struct StaticRule {
    pub(super) key: &'static str,
    pub(super) policy: ResolvedFilePolicy,
}

pub(super) const fn source_rule(
    key: &'static str,
    enforce_ast: bool,
    dialect: AnalyzerDialect,
) -> StaticRule {
    StaticRule {
        key,
        policy: ResolvedFilePolicy {
            kind: FileArtifactKind::SourceCode,
            audit_treatment: if enforce_ast {
                AuditTreatment::AstDeep
            } else {
                AuditTreatment::TextEloc
            },
            projection_treatment: ProjectionTreatment::Writable,
            dialect,
            matched_known: true,
            has_explicit_override: false,
            allow_in_agent_projection: true,
            allow_commit_in_strict: true,
            enforce_ast_audit: enforce_ast,
            enforce_density_guard: true,
            min_batch_turnover_exempt: false,
            projection_weight_bps: BASIS_POINTS_ONE,
            batch_add_weight_bps: BASIS_POINTS_ONE,
            file_add_floor_tenths: 0,
            new_file_add_ceiling_tenths: 2400,
            existing_add_ceiling_tenths: 1800,
            refactor_add_ceiling_tenths: 2600,
            file_del_ceiling_tenths: 1200,
            max_file_bytes: 256 * 1024,
        },
    }
}

pub(super) const fn doc_rule(
    key: &'static str,
    max_add_lines: u32,
    max_del_lines: u32,
) -> StaticRule {
    doc_rule_with_treatment(
        key,
        AuditTreatment::TextEloc,
        AnalyzerDialect::GenericText,
        max_add_lines,
        max_del_lines,
    )
}

const fn config_rule(key: &'static str, max_add_lines: u32, max_del_lines: u32) -> StaticRule {
    doc_rule_with_treatment(
        key,
        AuditTreatment::SecretAndConflict,
        AnalyzerDialect::ConfigManifest,
        max_add_lines,
        max_del_lines,
    )
}

const fn doc_rule_with_treatment(
    key: &'static str,
    audit_treatment: AuditTreatment,
    dialect: AnalyzerDialect,
    max_add_lines: u32,
    max_del_lines: u32,
) -> StaticRule {
    StaticRule {
        key,
        policy: ResolvedFilePolicy {
            kind: FileArtifactKind::Documentation,
            audit_treatment,
            projection_treatment: ProjectionTreatment::Writable,
            dialect,
            matched_known: true,
            has_explicit_override: false,
            allow_in_agent_projection: true,
            allow_commit_in_strict: true,
            enforce_ast_audit: false,
            enforce_density_guard: false,
            min_batch_turnover_exempt: true,
            projection_weight_bps: 5_000,
            batch_add_weight_bps: 2_500,
            file_add_floor_tenths: 10,
            new_file_add_ceiling_tenths: max_add_lines * 10,
            existing_add_ceiling_tenths: max_add_lines * 10,
            refactor_add_ceiling_tenths: max_add_lines * 10,
            file_del_ceiling_tenths: max_del_lines * 10,
            max_file_bytes: 512 * 1024,
        },
    }
}

const fn invalid_garbage_rule(key: &'static str) -> StaticRule {
    StaticRule {
        key,
        policy: ResolvedFilePolicy {
            kind: FileArtifactKind::InvalidOther,
            audit_treatment: AuditTreatment::Exempt,
            projection_treatment: ProjectionTreatment::Excluded,
            dialect: AnalyzerDialect::None,
            matched_known: true,
            has_explicit_override: false,
            allow_in_agent_projection: false,
            allow_commit_in_strict: false,
            enforce_ast_audit: false,
            enforce_density_guard: false,
            min_batch_turnover_exempt: true,
            projection_weight_bps: BASIS_POINTS_ONE,
            batch_add_weight_bps: 0,
            file_add_floor_tenths: 0,
            new_file_add_ceiling_tenths: 0,
            existing_add_ceiling_tenths: 0,
            refactor_add_ceiling_tenths: 0,
            file_del_ceiling_tenths: 0,
            max_file_bytes: 0,
        },
    }
}

pub(super) const fn controlled_asset_rule(
    key: &'static str,
    allow_strict: bool,
    max_bytes: u64,
) -> StaticRule {
    StaticRule {
        key,
        policy: ResolvedFilePolicy {
            kind: FileArtifactKind::InvalidOther,
            audit_treatment: AuditTreatment::BinaryBounded,
            projection_treatment: ProjectionTreatment::Writable,
            dialect: AnalyzerDialect::None,
            matched_known: true,
            has_explicit_override: false,
            allow_in_agent_projection: true,
            allow_commit_in_strict: allow_strict,
            enforce_ast_audit: false,
            enforce_density_guard: false,
            min_batch_turnover_exempt: true,
            projection_weight_bps: BASIS_POINTS_ONE,
            batch_add_weight_bps: 0,
            file_add_floor_tenths: 0,
            new_file_add_ceiling_tenths: 0,
            existing_add_ceiling_tenths: 0,
            refactor_add_ceiling_tenths: 0,
            file_del_ceiling_tenths: 0,
            max_file_bytes: max_bytes,
        },
    }
}

/// Strictly ASCII-sorted exact special filenames (`O(log K)` binary search).
pub(super) const SPECIAL_FILENAME_RULES: &[StaticRule] = &[
    invalid_garbage_rule(".ds_store"),
    config_rule(".editorconfig", 300, 200),
    config_rule(".env", 300, 200),
    config_rule(".gitattributes", 300, 200),
    config_rule(".gitignore", 300, 200),
    config_rule(".gitmodules", 300, 200),
    controlled_asset_rule("cargo.lock", true, 2 * 1024 * 1024),
    doc_rule("cmakelists.txt", 300, 200),
    doc_rule("dockerfile", 300, 200),
    doc_rule("justfile", 300, 200),
    doc_rule("makefile", 300, 200),
    controlled_asset_rule("package-lock.json", true, 2 * 1024 * 1024),
];

/// Strictly ASCII-sorted filename prefix rules (`prefix:<stem>`).
pub(super) const PREFIX_FILENAME_RULES: &[StaticRule] = &[config_rule("prefix:.env.", 300, 200)];

/// Strictly ASCII-sorted compound multi-segment extensions (`O(log K)` binary search).
pub(super) const COMPOUND_EXT_RULES: &[StaticRule] = &[
    source_rule(".d.cts", false, AnalyzerDialect::TypeScript),
    source_rule(".d.mts", false, AnalyzerDialect::TypeScript),
    source_rule(".d.ts", false, AnalyzerDialect::TypeScript),
    controlled_asset_rule(".tar.gz", false, 64 * 1024),
];

/// Strictly ASCII-sorted single-segment extensions (`O(log K)` binary search).
pub(super) const DEFAULT_EXT_RULES: &[StaticRule] = &[
    controlled_asset_rule(".7z", false, 64 * 1024),
    doc_rule(".adoc", 600, 400),
    invalid_garbage_rule(".bak"),
    source_rule(".bash", true, AnalyzerDialect::Shell),
    source_rule(".c", false, AnalyzerDialect::GenericText),
    source_rule(".cc", false, AnalyzerDialect::GenericText),
    config_rule(".cfg", 300, 200),
    controlled_asset_rule(".cjs", false, 64 * 1024),
    invalid_garbage_rule(".class"),
    config_rule(".conf", 300, 200),
    source_rule(".cpp", false, AnalyzerDialect::GenericText),
    source_rule(".cs", false, AnalyzerDialect::GenericText),
    source_rule(".css", false, AnalyzerDialect::GenericText),
    source_rule(".cts", true, AnalyzerDialect::TypeScript),
    invalid_garbage_rule(".dll"),
    invalid_garbage_rule(".dylib"),
    config_rule(".env", 300, 200),
    invalid_garbage_rule(".exe"),
    source_rule(".gd", true, AnalyzerDialect::GdScript),
    controlled_asset_rule(".gif", true, 256 * 1024),
    source_rule(".go", false, AnalyzerDialect::Go),
    config_rule(".godot", 300, 200),
    controlled_asset_rule(".gz", false, 64 * 1024),
    source_rule(".h", false, AnalyzerDialect::GenericText),
    source_rule(".hpp", false, AnalyzerDialect::GenericText),
    controlled_asset_rule(".ico", true, 64 * 1024),
    config_rule(".ini", 300, 200),
    source_rule(".java", false, AnalyzerDialect::GenericText),
    controlled_asset_rule(".jpeg", true, 256 * 1024),
    controlled_asset_rule(".jpg", true, 256 * 1024),
    controlled_asset_rule(".js", false, 64 * 1024),
    config_rule(".json", 300, 200),
    controlled_asset_rule(".jsx", false, 64 * 1024),
    source_rule(".kt", false, AnalyzerDialect::GenericText),
    invalid_garbage_rule(".log"),
    source_rule(".lua", false, AnalyzerDialect::GenericText),
    doc_rule(".md", 600, 400),
    doc_rule(".mdx", 600, 400),
    controlled_asset_rule(".mjs", false, 64 * 1024),
    source_rule(".mts", true, AnalyzerDialect::TypeScript),
    invalid_garbage_rule(".o"),
    invalid_garbage_rule(".obj"),
    doc_rule(".org", 600, 400),
    invalid_garbage_rule(".pdb"),
    controlled_asset_rule(".pdf", true, 512 * 1024),
    controlled_asset_rule(".png", true, 256 * 1024),
    config_rule(".properties", 300, 200),
    source_rule(".ps1", true, AnalyzerDialect::PowerShell),
    source_rule(".psd1", true, AnalyzerDialect::PowerShell),
    source_rule(".psm1", true, AnalyzerDialect::PowerShell),
    source_rule(".py", true, AnalyzerDialect::Python),
    invalid_garbage_rule(".pyc"),
    invalid_garbage_rule(".pyo"),
    source_rule(".rs", true, AnalyzerDialect::Rust),
    doc_rule(".rst", 600, 400),
    source_rule(".scss", false, AnalyzerDialect::GenericText),
    source_rule(".sh", true, AnalyzerDialect::Shell),
    invalid_garbage_rule(".so"),
    source_rule(".sql", false, AnalyzerDialect::GenericText),
    source_rule(".svelte", false, AnalyzerDialect::GenericText),
    controlled_asset_rule(".svg", true, 128 * 1024),
    source_rule(".swift", false, AnalyzerDialect::GenericText),
    invalid_garbage_rule(".swo"),
    invalid_garbage_rule(".swp"),
    controlled_asset_rule(".tar", false, 64 * 1024),
    invalid_garbage_rule(".tmp"),
    config_rule(".toml", 300, 200),
    doc_rule(".tres", 400, 300),
    source_rule(".ts", true, AnalyzerDialect::TypeScript),
    doc_rule(".tscn", 400, 300),
    source_rule(".tsx", true, AnalyzerDialect::TypeScript),
    controlled_asset_rule(".txc", false, 0),
    controlled_asset_rule(".txp", false, 0),
    doc_rule(".txt", 600, 400),
    source_rule(".vue", false, AnalyzerDialect::GenericText),
    controlled_asset_rule(".wasm", false, 64 * 1024),
    controlled_asset_rule(".webp", true, 256 * 1024),
    config_rule(".xml", 300, 200),
    config_rule(".yaml", 300, 200),
    config_rule(".yml", 300, 200),
    controlled_asset_rule(".zip", false, 64 * 1024),
    source_rule(".zsh", true, AnalyzerDialect::Shell),
];
