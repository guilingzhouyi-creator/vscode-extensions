//! Module: fg-core::diagnostics::record — Structured Diagnostic Record
//! File Path: crates/fg-core/src/diagnostics/record.rs
//! Architecture Role: Declares the structured diagnostic record schema for passive commercial logging.
//! Dependencies & Triggers: Consumed by fg-core::diagnostics and rotating sinks.
//! Responsibilities: Serde serialization for OpenTelemetry and JSONL compliance.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard

use std::sync::OnceLock;

use chrono::{Datelike, Timelike};

/// Schema version emitted on all structured JSONL diagnostic records.
pub const DIAGNOSTIC_SCHEMA_VERSION: u8 = 1;

const fn default_schema_version() -> u8 {
    DIAGNOSTIC_SCHEMA_VERSION
}

/// Formats the current UTC timestamp (ISO-8601 extended UTC with microseconds) into a stack buffer
/// with zero heap allocation.
#[must_use]
pub fn format_utc_rfc3339_micros(buf: &mut [u8; 32]) -> &str {
    let now = chrono::Utc::now();
    let year = now.year().clamp(0, 9999) as u32;
    let month = now.month().min(12);
    let day = now.day().min(31);
    let hour = now.hour().min(23);
    let min = now.minute().min(59);
    let sec = now.second().min(59);
    let micros = (now.nanosecond() / 1000).min(999_999);

    let write_two = |dst: &mut [u8], val: u32| {
        dst[0] = b'0' + ((val / 10) % 10) as u8;
        dst[1] = b'0' + (val % 10) as u8;
    };
    write_two(&mut buf[0..2], year / 100);
    write_two(&mut buf[2..4], year % 100);
    buf[4] = b'-';
    write_two(&mut buf[5..7], month);
    buf[7] = b'-';
    write_two(&mut buf[8..10], day);
    buf[10] = b'T';
    write_two(&mut buf[11..13], hour);
    buf[13] = b':';
    write_two(&mut buf[14..16], min);
    buf[16] = b':';
    write_two(&mut buf[17..19], sec);
    buf[19] = b'.';
    write_two(&mut buf[20..22], micros / 10_000);
    write_two(&mut buf[22..24], (micros / 100) % 100);
    write_two(&mut buf[24..26], micros % 100);
    buf[26] = b'Z';
    std::str::from_utf8(&buf[..27]).unwrap_or("1970-01-01T00:00:00.000000Z")
}

/// Standardized commercial diagnostic record serialized as JSON Lines (JSONL).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DiagnosticRecord {
    /// Structured JSONL diagnostic schema version.
    #[serde(default = "default_schema_version")]
    pub schema: u8,
    /// Process-wide monotonically increasing sequence number.
    #[serde(default)]
    pub seq: u64,
    /// RFC 3339 / ISO 8601 UTC timestamp with microsecond precision.
    pub timestamp: String,
    /// Canonical log level in uppercase ("TRACE", "DEBUG", "INFO", "WARN", "ERROR").
    pub level: String,
    /// Originating subsystem / target path.
    pub target: String,
    /// Optional semantic event identifier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// Unique correlation trace identifier.
    pub trace_id: String,
    /// Operating system process identifier.
    pub pid: u32,
    /// Product edition.
    pub edition: String,
    /// Active CLI subcommand if registered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<String>,
    /// Optional span execution duration in microseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_us: Option<u64>,
    /// Sanitized human message.
    pub message: String,
    /// Extracted governance rule ID if present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    /// Optional structured attribute payload.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<serde_json::Value>,
}

/// Zero-clone borrowed diagnostic record serialized as JSONL without per-field `String` allocations.
#[derive(Debug, serde::Serialize)]
pub struct BorrowedDiagnosticRecord<'a> {
    /// Structured JSONL diagnostic schema version.
    pub schema: u8,
    /// Process-wide monotonically increasing sequence number.
    pub seq: u64,
    /// RFC 3339 / ISO 8601 UTC timestamp with microsecond precision.
    pub timestamp: &'a str,
    /// Canonical uppercase log level ("TRACE", "DEBUG", "INFO", "WARN", "ERROR").
    pub level: &'a str,
    /// Originating subsystem / target path.
    pub target: &'a str,
    /// Optional semantic event identifier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<&'a str>,
    /// Unique correlation trace identifier.
    pub trace_id: &'a str,
    /// Operating system process identifier.
    pub pid: u32,
    /// Product edition.
    pub edition: &'a str,
    /// Active CLI subcommand if registered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<&'a str>,
    /// Optional span execution duration in microseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_us: Option<u64>,
    /// Sanitized human message.
    pub message: &'a str,
    /// Extracted governance rule ID if present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<&'a str>,
    /// Optional structured attribute payload.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<&'a serde_json::Value>,
}

static TRACE_ID: OnceLock<String> = OnceLock::new();

/// Returns the stable correlation trace ID for this process.
pub fn trace_id() -> &'static str {
    TRACE_ID.get_or_init(|| {
        std::env::var(crate::constants::env::ENV_TRACE_ID).unwrap_or_else(|_| {
            let pid = std::process::id();
            let now = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
            format!("tx-{pid}-{now:x}")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_id_starts_with_prefix_and_contains_pid() {
        let tid = trace_id();
        assert!(
            tid.starts_with("tx-"),
            "trace ID must start with tx-: {tid}"
        );
        let pid = std::process::id();
        assert!(
            tid.contains(&pid.to_string()),
            "trace ID must contain process ID: {tid}"
        );
    }

    #[test]
    fn diagnostic_record_serializes_to_standard_jsonl() {
        let mut ts_buf = [0u8; 32];
        let ts = format_utc_rfc3339_micros(&mut ts_buf);
        assert_eq!(ts.len(), 27);
        assert!(ts.ends_with('Z'));

        let record = DiagnosticRecord {
            schema: DIAGNOSTIC_SCHEMA_VERSION,
            seq: 7,
            timestamp: "2026-11-05T00:15:30.123456Z".to_string(),
            level: "WARN".to_string(),
            target: "fg_gate::commit_guard".to_string(),
            event: Some("policy_rejection".to_string()),
            trace_id: "tx-test-123".to_string(),
            pid: 1234,
            edition: "engineering".to_string(),
            subcommand: Some("commit".to_string()),
            duration_us: Some(420),
            message: "Header length must be at least 15 characters".to_string(),
            rule_id: Some("FGT-MSG-001".to_string()),
            attributes: Some(serde_json::json!({ "exit_code": 1 })),
        };

        let serialized = serde_json::to_string(&record).expect("must serialize");
        assert!(serialized.contains("\"timestamp\":\"2026-11-05T00:15:30.123456Z\""));
        assert!(serialized.contains("\"level\":\"WARN\""));
        assert!(serialized.contains("\"rule_id\":\"FGT-MSG-001\""));
        assert!(serialized.contains("\"event\":\"policy_rejection\""));
        assert!(serialized.contains("\"exit_code\":1"));
    }
}
