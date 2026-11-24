//! Module: fg-core::models::file_taxonomy::catalog — Built-In Extension & Manifest Catalog
//! File Path: crates/fg-core/src/models/file_taxonomy/catalog.rs
//! Architecture Role: Compile-time taxonomy defaults (`SourceCode`, `Documentation`, `InvalidOther`)
//!   for [`FileTaxonomyPolicy`].

use super::{FileArtifactKind, ResolvedFilePolicy, BASIS_POINTS_ONE};

#[derive(Clone, Copy)]
pub(super) struct StaticRule {
    pub(super) key: &'static str,
    pub(super) policy: ResolvedFilePolicy,
}

pub(super) const fn source_rule(key: &'static str, enforce_ast: bool) -> StaticRule {
    StaticRule {
        key,
        policy: ResolvedFilePolicy {
            kind: FileArtifactKind::SourceCode,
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
    StaticRule {
        key,
        policy: ResolvedFilePolicy {
            kind: FileArtifactKind::Documentation,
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

pub(super) const SPECIAL_FILENAME_RULES: &[StaticRule] = &[
    controlled_asset_rule("cargo.lock", true, 2 * 1024 * 1024),
    controlled_asset_rule("package-lock.json", true, 2 * 1024 * 1024),
    doc_rule("makefile", 300, 200),
    doc_rule("dockerfile", 300, 200),
    doc_rule("cmakelists.txt", 300, 200),
    doc_rule("justfile", 300, 200),
    doc_rule(".gitignore", 300, 200),
    doc_rule(".gitattributes", 300, 200),
    doc_rule(".gitmodules", 300, 200),
    doc_rule(".editorconfig", 300, 200),
    invalid_garbage_rule(".ds_store"),
];

pub(super) const DEFAULT_EXT_RULES: &[StaticRule] = &[
    // SourceCode — AST-capable native Rust, TypeScript, Python, GDScript, and Shell
    source_rule(".rs", true),
    source_rule(".ts", true),
    source_rule(".tsx", true),
    source_rule(".mts", true),
    source_rule(".cts", true),
    source_rule(".py", true),
    source_rule(".gd", true),
    source_rule(".sh", true),
    source_rule(".bash", true),
    source_rule(".zsh", true),
    source_rule(".ps1", true),
    source_rule(".psm1", true),
    source_rule(".psd1", true),
    // SourceCode — 5D ELOC & text gate (no external AST parser)
    source_rule(".go", false),
    source_rule(".c", false),
    source_rule(".cc", false),
    source_rule(".cpp", false),
    source_rule(".h", false),
    source_rule(".hpp", false),
    source_rule(".java", false),
    source_rule(".kt", false),
    source_rule(".cs", false),
    source_rule(".swift", false),
    source_rule(".sql", false),
    source_rule(".lua", false),
    source_rule(".vue", false),
    source_rule(".svelte", false),
    source_rule(".css", false),
    source_rule(".scss", false),
    // Documentation & declarative manifests
    doc_rule(".md", 600, 400),
    doc_rule(".mdx", 600, 400),
    doc_rule(".rst", 600, 400),
    doc_rule(".adoc", 600, 400),
    doc_rule(".txt", 600, 400),
    doc_rule(".org", 600, 400),
    doc_rule(".toml", 300, 200),
    doc_rule(".yaml", 300, 200),
    doc_rule(".yml", 300, 200),
    doc_rule(".json", 300, 200),
    doc_rule(".ini", 300, 200),
    doc_rule(".cfg", 300, 200),
    doc_rule(".conf", 300, 200),
    doc_rule(".xml", 300, 200),
    doc_rule(".tscn", 400, 300),
    doc_rule(".tres", 400, 300),
    doc_rule(".godot", 300, 200),
    // InvalidOther — explicit garbage / build artifact blacklist
    invalid_garbage_rule(".tmp"),
    invalid_garbage_rule(".bak"),
    invalid_garbage_rule(".swp"),
    invalid_garbage_rule(".swo"),
    invalid_garbage_rule(".log"),
    invalid_garbage_rule(".pyc"),
    invalid_garbage_rule(".pyo"),
    invalid_garbage_rule(".o"),
    invalid_garbage_rule(".obj"),
    invalid_garbage_rule(".pdb"),
    invalid_garbage_rule(".exe"),
    invalid_garbage_rule(".dll"),
    invalid_garbage_rule(".so"),
    invalid_garbage_rule(".dylib"),
    invalid_garbage_rule(".class"),
    // InvalidOther — JS removed from kernel AST; allowed only as bounded non-AST script when configured or non-strict
    controlled_asset_rule(".js", false, 64 * 1024),
    controlled_asset_rule(".jsx", false, 64 * 1024),
    controlled_asset_rule(".mjs", false, 64 * 1024),
    controlled_asset_rule(".cjs", false, 64 * 1024),
    // InvalidOther — binary assets & archives
    controlled_asset_rule(".png", true, 256 * 1024),
    controlled_asset_rule(".jpg", true, 256 * 1024),
    controlled_asset_rule(".jpeg", true, 256 * 1024),
    controlled_asset_rule(".webp", true, 256 * 1024),
    controlled_asset_rule(".gif", true, 256 * 1024),
    controlled_asset_rule(".ico", true, 64 * 1024),
    controlled_asset_rule(".svg", true, 128 * 1024),
    controlled_asset_rule(".pdf", true, 512 * 1024),
    controlled_asset_rule(".zip", false, 64 * 1024),
    controlled_asset_rule(".7z", false, 64 * 1024),
    controlled_asset_rule(".tar", false, 64 * 1024),
    controlled_asset_rule(".gz", false, 64 * 1024),
    controlled_asset_rule(".wasm", false, 64 * 1024),
    controlled_asset_rule(".txc", false, 0),
    controlled_asset_rule(".txp", false, 0),
];
