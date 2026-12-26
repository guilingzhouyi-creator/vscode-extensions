//! Module: fg-core::models::fractal_limits::codec — Binary Wire Codec for Limit Overrides
//! File Path: crates/fg-core/src/models/fractal_limits/codec.rs
//! Architecture Role: Encodes and decodes masked binary [`FractalLimitOverrides`] frames inside `TXPF` v3.

use crate::error::{FractalError, FractalResult};
use crate::models::branch_policy::wire_decode::{read_u32, read_u64, read_u8};
use crate::models::branch_policy::wire_encode::{write_u32, write_u64, write_u8};

use super::{FractalLimitOverrides, GlobalQuotaOverride, TierLimitOverride};

const MASK_SUBAGENT: u8 = 1 << 0;
const MASK_CARD: u8 = 1 << 1;
const MASK_CELL: u8 = 1 << 2;
const MASK_GLOBAL: u8 = 1 << 3;
const ALLOWED_OVERRIDE_MASK: u8 = MASK_SUBAGENT | MASK_CARD | MASK_CELL | MASK_GLOBAL;

impl TierLimitOverride {
    fn encode_into(&self, out: &mut Vec<u8>) {
        write_u32(out, self.max_writable_files);
        write_u32(out, self.max_sparse_root_shared);
        write_u32(out, self.max_batch_files);
        write_u32(out, self.max_batch_refactor_files);
        write_u32(out, self.max_batch_add_eloc_tenths);
        write_u32(out, self.max_batch_refactor_add_eloc_tenths);
        write_u32(out, self.max_batch_del_eloc_tenths);
        write_u32(out, self.admission_cap_tenths);
        write_u64(out, self.max_batch_payload_bytes);
    }

    fn decode_from(payload: &[u8], cursor: &mut usize, label: &str) -> FractalResult<Self> {
        let parsed = Self {
            max_writable_files: read_u32(payload, cursor, "max_writable_files")?,
            max_sparse_root_shared: read_u32(payload, cursor, "max_sparse_root_shared")?,
            max_batch_files: read_u32(payload, cursor, "max_batch_files")?,
            max_batch_refactor_files: read_u32(payload, cursor, "max_batch_refactor_files")?,
            max_batch_add_eloc_tenths: read_u32(payload, cursor, "max_batch_add_eloc_tenths")?,
            max_batch_refactor_add_eloc_tenths: read_u32(
                payload,
                cursor,
                "max_batch_refactor_add_eloc_tenths",
            )?,
            max_batch_del_eloc_tenths: read_u32(payload, cursor, "max_batch_del_eloc_tenths")?,
            admission_cap_tenths: read_u32(payload, cursor, "admission_cap_tenths")?,
            max_batch_payload_bytes: read_u64(payload, cursor, "max_batch_payload_bytes")?,
        };
        parsed.validate_internal(label)?;
        Ok(parsed)
    }
}

impl GlobalQuotaOverride {
    fn encode_into(&self, out: &mut Vec<u8>) {
        write_u32(out, self.max_concurrent_worktrees);
        write_u32(out, self.max_total_materialized_files);
        write_u32(out, self.max_cow_shared_files_ceiling);
        write_u32(out, self.max_consecutive_micro_commits);
        write_u64(out, self.max_workspace_disk_bytes);
    }

    fn decode_from(payload: &[u8], cursor: &mut usize) -> FractalResult<Self> {
        let parsed = Self {
            max_concurrent_worktrees: read_u32(payload, cursor, "max_concurrent_worktrees")?,
            max_total_materialized_files: read_u32(
                payload,
                cursor,
                "max_total_materialized_files",
            )?,
            max_cow_shared_files_ceiling: read_u32(
                payload,
                cursor,
                "max_cow_shared_files_ceiling",
            )?,
            max_consecutive_micro_commits: read_u32(
                payload,
                cursor,
                "max_consecutive_micro_commits",
            )?,
            max_workspace_disk_bytes: read_u64(payload, cursor, "max_workspace_disk_bytes")?,
        };
        parsed.validate()?;
        Ok(parsed)
    }
}

impl FractalLimitOverrides {
    /// Encodes override mask and active tier/global blocks into compact binary bytes.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when monotonicity or limit invariants fail.
    pub fn encode_binary(&self, out: &mut Vec<u8>) -> FractalResult<()> {
        self.validate_monotonicity()?;
        let mut mask = 0u8;
        if self.sub_agent.is_some() {
            mask |= MASK_SUBAGENT;
        }
        if self.agent_card.is_some() {
            mask |= MASK_CARD;
        }
        if self.integration_cell.is_some() {
            mask |= MASK_CELL;
        }
        if self.global.is_some() {
            mask |= MASK_GLOBAL;
        }
        write_u8(out, mask);
        if let Some(ref sub) = self.sub_agent {
            sub.encode_into(out);
        }
        if let Some(ref card) = self.agent_card {
            card.encode_into(out);
        }
        if let Some(ref cell) = self.integration_cell {
            cell.encode_into(out);
        }
        if let Some(ref global) = self.global {
            global.encode_into(out);
        }
        Ok(())
    }

    /// Decodes a binary `FractalLimitOverrides` block and enforces monotonicity invariants.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on reserved mask bits, truncation, or non-monotonic bounds.
    pub fn decode_binary(payload: &[u8], cursor: &mut usize) -> FractalResult<Self> {
        let mask = read_u8(payload, cursor, "limit_override_mask")?;
        if mask & !ALLOWED_OVERRIDE_MASK != 0 {
            return Err(FractalError::PolicyViolation(format!(
                "reserved bit set in fractal limit override mask (0x{mask:02X})"
            )));
        }
        let sub_agent = if (mask & MASK_SUBAGENT) != 0 {
            Some(TierLimitOverride::decode_from(
                payload,
                cursor,
                "sub-agent",
            )?)
        } else {
            None
        };
        let agent_card = if (mask & MASK_CARD) != 0 {
            Some(TierLimitOverride::decode_from(
                payload,
                cursor,
                "agent-card",
            )?)
        } else {
            None
        };
        let integration_cell = if (mask & MASK_CELL) != 0 {
            Some(TierLimitOverride::decode_from(
                payload,
                cursor,
                "integration-cell",
            )?)
        } else {
            None
        };
        let global = if (mask & MASK_GLOBAL) != 0 {
            Some(GlobalQuotaOverride::decode_from(payload, cursor)?)
        } else {
            None
        };
        let decoded = Self {
            sub_agent,
            agent_card,
            integration_cell,
            global,
        };
        decoded.validate_monotonicity()?;
        Ok(decoded)
    }
}
