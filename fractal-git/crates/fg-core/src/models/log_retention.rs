//! Module: fg-core::models::log_retention — Automated Structured Log Disk-GC Policy
//! File Path: crates/fg-core/src/models/log_retention.rs
//! Architecture Role: Defines sealed policy parameters controlling automated disk garbage
//!   collection for Taxis's JJ-style structured operation & diagnostic logs, including ±3-day
//!   anomaly pinning, 7-day lossy high-ratio compression, and 14-day progressive disk expiry.
//! Dependencies & Triggers: Embedded inside TXPF v4 `SealedPolicyPayload`; enforced by `fg-storage`.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-POL-001`: Encrypted binary policy vault governance

use crate::error::{FractalError, FractalResult};
use crate::models::branch_policy::wire_decode::{read_bool, read_u16, read_u64};
use crate::models::branch_policy::wire_encode::{write_bool, write_u16, write_u64};

/// Default anomaly context pinning window in days (`±3` days before & after an anomaly).
pub const DEFAULT_ANOMALY_WINDOW_DAYS: u16 = 3;
/// Default age in days after which normal logs undergo lossy high-ratio disk compression.
pub const DEFAULT_LOSSY_COMPRESS_AFTER_DAYS: u16 = 7;
/// Default age in days at which normal logs finish progressive reclamation and disappear from disk.
pub const DEFAULT_EXPIRE_AFTER_DAYS: u16 = 14;
/// Default disk budget for uncompressed hot normal log segments (4 MiB).
pub const DEFAULT_MAX_HOT_LOG_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum configurable retention horizon in days (365 days).
pub const MAX_LOG_RETENTION_DAYS: u16 = 365;

/// Sealed retention and automated disk-GC configuration for structured operation & diagnostic logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogRetentionPolicy {
    /// Whether automatic background/triggered disk GC is enabled.
    pub auto_gc_enabled: bool,
    /// Half-width of the anomaly trace preservation window in days (`±N` days around each anomaly).
    pub anomaly_window_days: u16,
    /// Age threshold (days) when normal logs enter lossy high-ratio disk compression.
    pub lossy_compress_after_days: u16,
    /// Age threshold (days) when normal logs complete progressive disk eviction and vanish.
    pub expire_after_days: u16,
    /// Soft byte ceiling for hot uncompressed normal log segments before triggering early roll.
    pub max_hot_disk_bytes: u64,
}

impl Default for LogRetentionPolicy {
    fn default() -> Self {
        Self {
            auto_gc_enabled: true,
            anomaly_window_days: DEFAULT_ANOMALY_WINDOW_DAYS,
            lossy_compress_after_days: DEFAULT_LOSSY_COMPRESS_AFTER_DAYS,
            expire_after_days: DEFAULT_EXPIRE_AFTER_DAYS,
            max_hot_disk_bytes: DEFAULT_MAX_HOT_LOG_BYTES,
        }
    }
}

impl LogRetentionPolicy {
    /// Validates monotonic day thresholds and non-zero byte budgets.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when day windows are inverted or out of bounds.
    pub fn validate(&self) -> FractalResult<()> {
        if self.anomaly_window_days == 0 || self.anomaly_window_days > 30 {
            return Err(FractalError::PolicyViolation(format!(
                "anomaly_window_days ({}) must be in 1..=30",
                self.anomaly_window_days
            )));
        }
        if self.lossy_compress_after_days <= self.anomaly_window_days
            || self.lossy_compress_after_days > MAX_LOG_RETENTION_DAYS
        {
            return Err(FractalError::PolicyViolation(format!(
                "lossy_compress_after_days ({}) must be > anomaly_window_days ({}) and <= {MAX_LOG_RETENTION_DAYS}",
                self.lossy_compress_after_days, self.anomaly_window_days
            )));
        }
        if self.expire_after_days <= self.lossy_compress_after_days
            || self.expire_after_days > MAX_LOG_RETENTION_DAYS
        {
            return Err(FractalError::PolicyViolation(format!(
                "expire_after_days ({}) must be > lossy_compress_after_days ({}) and <= {MAX_LOG_RETENTION_DAYS}",
                self.expire_after_days, self.lossy_compress_after_days
            )));
        }
        if self.max_hot_disk_bytes < 64 * 1024 {
            return Err(FractalError::PolicyViolation(format!(
                "max_hot_disk_bytes ({}) must be at least 65536 bytes",
                self.max_hot_disk_bytes
            )));
        }
        Ok(())
    }

    /// Encodes `LogRetentionPolicy` into 15 compact binary bytes.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::validate`] errors.
    pub fn encode_binary(&self, out: &mut Vec<u8>) -> FractalResult<()> {
        self.validate()?;
        write_bool(out, self.auto_gc_enabled);
        write_u16(out, self.anomaly_window_days);
        write_u16(out, self.lossy_compress_after_days);
        write_u16(out, self.expire_after_days);
        write_u64(out, self.max_hot_disk_bytes);
        Ok(())
    }

    /// Decodes `LogRetentionPolicy` from `payload` at `cursor`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on truncation or invalid thresholds.
    pub fn decode_binary(payload: &[u8], cursor: &mut usize) -> FractalResult<Self> {
        let auto_gc_enabled = read_bool(payload, cursor, "log_auto_gc_enabled")?;
        let anomaly_window_days = read_u16(payload, cursor, "log_anomaly_window_days")?;
        let lossy_compress_after_days = read_u16(payload, cursor, "log_lossy_after_days")?;
        let expire_after_days = read_u16(payload, cursor, "log_expire_after_days")?;
        let max_hot_disk_bytes = read_u64(payload, cursor, "log_max_hot_disk_bytes")?;
        let policy = Self {
            auto_gc_enabled,
            anomaly_window_days,
            lossy_compress_after_days,
            expire_after_days,
            max_hot_disk_bytes,
        };
        policy.validate()?;
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_retention_policy_round_trips_and_validates() {
        let mut policy = LogRetentionPolicy::default();
        assert!(policy.auto_gc_enabled);
        assert_eq!(policy.anomaly_window_days, 3);
        assert_eq!(policy.lossy_compress_after_days, 7);
        assert_eq!(policy.expire_after_days, 14);

        policy.auto_gc_enabled = false;
        let mut buf = Vec::new();
        policy.encode_binary(&mut buf).expect("encode");
        assert_eq!(buf.len(), 15);
        let mut cursor = 0usize;
        let decoded = LogRetentionPolicy::decode_binary(&buf, &mut cursor).expect("decode");
        assert_eq!(cursor, buf.len());
        assert_eq!(decoded, policy);

        let bad = LogRetentionPolicy {
            expire_after_days: 7,
            ..LogRetentionPolicy::default()
        };
        assert!(bad.validate().is_err());

        let mut bad_lossy = LogRetentionPolicy {
            lossy_compress_after_days: DEFAULT_ANOMALY_WINDOW_DAYS,
            ..LogRetentionPolicy::default()
        };
        assert!(bad_lossy.validate().is_err());

        bad_lossy.lossy_compress_after_days = DEFAULT_ANOMALY_WINDOW_DAYS - 1;
        assert!(bad_lossy.validate().is_err());
    }
}
