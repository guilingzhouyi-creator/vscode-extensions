//! Module: fg-core — CLI-First Call Contract & Refusal Code Placeholders
//! File Path: crates/fg-core/src/traits/call_contract.rs
//! Architecture Role: Defines machine-discoverable call contracts, structured refusal codes,
//!   and the trait placeholder (`CallSurfaceAdapter`) shared across CLI introspection surfaces.

use serde::{Deserialize, Serialize};

/// Canonical machine-readable refusal codes emitted by Taxis Ring 0 gates and storage layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionRefusalCode {
    EphemeralMergeBlocked,
    EphemeralPushBlocked,
    LwwSourceCodeBlocked,
    LwwPolicyDisabled,
    SeedTrackedCollision,
    OverlayScopeEscape,
    Ring0GateRejected,
    WarmSlotCorrupt,
    SurfaceNotWired,
}

const ALL_REFUSAL_CODES: &[ActionRefusalCode] = &[
    ActionRefusalCode::EphemeralMergeBlocked,
    ActionRefusalCode::EphemeralPushBlocked,
    ActionRefusalCode::LwwSourceCodeBlocked,
    ActionRefusalCode::LwwPolicyDisabled,
    ActionRefusalCode::SeedTrackedCollision,
    ActionRefusalCode::OverlayScopeEscape,
    ActionRefusalCode::Ring0GateRejected,
    ActionRefusalCode::WarmSlotCorrupt,
    ActionRefusalCode::SurfaceNotWired,
];

impl ActionRefusalCode {
    /// Returns the canonical snake_case wire spelling for this refusal code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EphemeralMergeBlocked => "ephemeral_merge_blocked",
            Self::EphemeralPushBlocked => "ephemeral_push_blocked",
            Self::LwwSourceCodeBlocked => "lww_source_code_blocked",
            Self::LwwPolicyDisabled => "lww_policy_disabled",
            Self::SeedTrackedCollision => "seed_tracked_collision",
            Self::OverlayScopeEscape => "overlay_scope_escape",
            Self::Ring0GateRejected => "ring0_gate_rejected",
            Self::WarmSlotCorrupt => "warm_slot_corrupt",
            Self::SurfaceNotWired => "surface_not_wired",
        }
    }

    /// Returns the complete static catalog of canonical refusal codes.
    #[must_use]
    pub const fn all() -> &'static [Self] {
        ALL_REFUSAL_CODES
    }
}

/// Structured refusal payload returned when an operation violates a Ring 0 invariant or stub boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRefusal {
    pub code: ActionRefusalCode,
    pub summary: String,
    pub remediation: String,
}

/// Declarative contract entry describing one CLI call surface and its possible refusal codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CallContractSpec {
    pub id: &'static str,
    pub group: &'static str,
    pub cli_subcommand: &'static str,
    pub cli_flags: &'static [&'static str],
    pub mutating: bool,
    pub ring0_gated: bool,
    pub refusal_codes: &'static [ActionRefusalCode],
    pub summary: &'static str,
}

/// Interface placeholder for external protocol adapters bound to the canonical CLI call catalog.
pub trait CallSurfaceAdapter: Send + Sync {
    /// Identifies the adapter surface name (e.g. `"cli"`).
    fn surface_name(&self) -> &'static str;

    /// Lists all supported call contracts backed by the CLI command registry.
    fn list_contracts(&self) -> &'static [CallContractSpec];

    /// Placeholder invocation hook returning `SurfaceNotWired` until an external adapter is bound.
    fn invoke_placeholder(&self, contract_id: &str) -> Result<(), ActionRefusal> {
        Err(ActionRefusal {
            code: ActionRefusalCode::SurfaceNotWired,
            summary: format!(
                "surface '{}' contract '{contract_id}' is CLI-only in this build",
                self.surface_name()
            ),
            remediation: "invoke the documented `taxis` CLI subcommand directly".to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{ActionRefusalCode, CallContractSpec, CallSurfaceAdapter};

    struct StubAdapter;

    impl CallSurfaceAdapter for StubAdapter {
        fn surface_name(&self) -> &'static str {
            "cli-only-stub"
        }

        fn list_contracts(&self) -> &'static [CallContractSpec] {
            &[]
        }
    }

    #[test]
    fn refusal_codes_are_unique_and_stub_reports_surface_not_wired() {
        let codes = ActionRefusalCode::all();
        let mut seen = HashSet::new();
        for code in codes {
            let wire = code.as_str();
            assert!(seen.insert(wire), "duplicate refusal wire code: {wire}");
            let serialized = serde_json::to_value(code).expect("serialize refusal code");
            assert_eq!(serialized, serde_json::json!(wire));
        }
        let refusal = StubAdapter
            .invoke_placeholder("taxis.vfs.write")
            .expect_err("placeholder must refuse");
        assert_eq!(refusal.code, ActionRefusalCode::SurfaceNotWired);
        assert!(refusal.summary.contains("taxis.vfs.write"));
    }
}
