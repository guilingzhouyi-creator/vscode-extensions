//! Module: fg-core — Structured Diagnostic Logging
//! File Path: crates/fg-core/src/diagnostics.rs
//! Architecture Role: Emits structured, level-filtered diagnostics to stderr without adding a
//!   logging dependency to the kernel's lowest layer.
//! Dependencies & Triggers: Used by any subsystem that needs to explain what it decided. Configured
//!   once at CLI start-up from `--log-level` or `TAXIS_LOG`.
//! Responsibilities: Hold the process-wide severity threshold, format one record per event, and stay
//!   allocation-free when the event is filtered out.
//! Exit Semantics & Design Rationale: Diagnostics go to stderr and never to stdout, because stdout
//!   carries machine-readable command output and a stray log line would corrupt a JSON consumer.
//!   A disabled level costs one atomic load and no formatting, so a hot path can call `trace!`
//!   freely; formatting a message that is then discarded is the usual reason logging becomes the
//!   thing everyone turns off.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::constants::{env as env_keys, Edition};
use crate::sanitizer::{sanitize_sensitive_tokens, split_rule_id};

pub mod record;
pub mod sink;

pub use record::*;
pub use sink::*;

/// Severity of a diagnostic record, ordered from most to least verbose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// Per-operation detail for diagnosing a specific failure.
    Trace = 0,
    /// Decisions and state transitions worth seeing while developing.
    Debug = 1,
    /// Normal lifecycle events an operator may want to see.
    Info = 2,
    /// Something unexpected that did not stop the operation.
    Warn = 3,
    /// An operation failed.
    Error = 4,
    /// Logging is off entirely.
    Off = 5,
}

impl LogLevel {
    /// Parses a level name case-insensitively.
    pub fn parse_str(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "trace" => Some(Self::Trace),
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" | "warning" => Some(Self::Warn),
            "error" => Some(Self::Error),
            "off" | "none" | "quiet" => Some(Self::Off),
            _ => None,
        }
    }

    /// Canonical lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
            Self::Off => "off",
        }
    }

    /// Canonical uppercase name without heap allocation.
    #[inline]
    pub const fn as_upper_str(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
            Self::Off => "OFF",
        }
    }

    /// Numeric rank used by the atomic threshold.
    #[inline(always)]
    const fn rank(self) -> u8 {
        self as u8
    }
}

impl std::fmt::Display for LogLevel {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A severity threshold as a value, not as process state.
///
/// The process-wide threshold below is one `Threshold`; a caller that must not depend on it — a test,
/// or a subsystem deciding its own verbosity — can build one and pass it instead. Separating the
/// value from the storage is what makes the level testable: while the only way to ask "is this level
/// admitted" read a global, two tests running in parallel could hold different thresholds and both
/// be wrong about the other's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Threshold {
    level: LogLevel,
}

impl Threshold {
    /// Creates a threshold admitting `level` and everything more severe.
    #[must_use]
    pub const fn at(level: LogLevel) -> Self {
        Self { level }
    }

    /// The default used when nothing has been configured.
    ///
    /// `Warn` rather than `Info`: an unconfigured run must stay quiet, because stdout carries
    /// machine-readable output and a stray narration line breaks a JSON consumer.
    #[must_use]
    pub const fn ambient() -> Self {
        Self::at(LogLevel::Warn)
    }

    /// The level this threshold sits at.
    #[must_use]
    pub const fn level(self) -> LogLevel {
        self.level
    }

    /// Reports whether a record at `level` would be admitted.
    #[inline(always)]
    #[must_use]
    pub const fn admits(self, level: LogLevel) -> bool {
        level.rank() >= self.level.rank()
    }
}

impl Default for Threshold {
    fn default() -> Self {
        Self::ambient()
    }
}
/// Process-wide severity threshold.
static THRESHOLD: AtomicU8 = AtomicU8::new(LogLevel::Warn as u8);
/// Tracks whether a file sink has been installed so non-diagnostic callers skip locking `FILE_SINK`.
static HAS_FILE_SINK: AtomicBool = AtomicBool::new(false);
/// Cached diagnostic environment flags (`0` = uninitialized, `1` = false, `2` = true).
static ENV_DIAGNOSTIC_CACHE: AtomicU8 = AtomicU8::new(0);
static SEQ_COUNTER: AtomicU64 = AtomicU64::new(1);
static EMITTED_RECORDS: AtomicU64 = AtomicU64::new(0);
static DROPPED_RECORDS: AtomicU64 = AtomicU64::new(0);

/// Telemetry snapshot reporting kernel diagnostic pipeline volume and rotation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct DiagnosticsStats {
    pub schema: u8,
    pub level: &'static str,
    pub has_file_sink: bool,
    pub emitted: u64,
    pub dropped: u64,
    pub rotations: u64,
}

/// Returns a lockless-friendly snapshot of diagnostic stream counters and rotation count.
#[must_use]
pub fn stats() -> DiagnosticsStats {
    let rotations = FILE_SINK
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(RotatingLogSink::rotations))
        .unwrap_or(0);
    DiagnosticsStats {
        schema: DIAGNOSTIC_SCHEMA_VERSION,
        level: level().as_str(),
        has_file_sink: HAS_FILE_SINK.load(Ordering::Acquire),
        emitted: EMITTED_RECORDS.load(Ordering::Relaxed),
        dropped: DROPPED_RECORDS.load(Ordering::Relaxed),
        rotations,
    }
}

fn read_env_diagnostic_flags() -> bool {
    std::env::var_os(env_keys::ENV_DIAGNOSTIC).is_some_and(|val| val == "1" || val == "true")
        || std::env::var_os(env_keys::ENV_DEV_MODE).is_some_and(|val| val == "1" || val == "true")
}

#[inline]
fn env_diagnostic_mode_cached() -> bool {
    match ENV_DIAGNOSTIC_CACHE.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let active = read_env_diagnostic_flags();
            ENV_DIAGNOSTIC_CACHE.store(if active { 2 } else { 1 }, Ordering::Relaxed);
            active
        }
    }
}

/// Sets the process-wide threshold, returning the previous value.
pub fn set_level(level: LogLevel) -> LogLevel {
    let previous = THRESHOLD.swap(level.rank(), Ordering::Relaxed);
    LogLevel::from_rank(previous)
}

/// Returns the current threshold.
#[inline(always)]
pub fn level() -> LogLevel {
    LogLevel::from_rank(THRESHOLD.load(Ordering::Relaxed))
}

/// Returns the process-wide threshold as a value.
#[inline(always)]
pub fn current_threshold() -> Threshold {
    Threshold::at(level())
}

impl LogLevel {
    /// Reconstructs a level from its stored rank.
    fn from_rank(rank: u8) -> Self {
        match rank {
            0 => Self::Trace,
            1 => Self::Debug,
            2 => Self::Info,
            3 => Self::Warn,
            4 => Self::Error,
            _ => Self::Off,
        }
    }
}

/// Configures logging from an explicit flag, then `TAXIS_LOG_LEVEL` / `TAXIS_LOG`, then default.
pub fn configure(flag: Option<&str>) {
    let env_diag = read_env_diagnostic_flags();
    ENV_DIAGNOSTIC_CACHE.store(if env_diag { 2 } else { 1 }, Ordering::Relaxed);
    let selected = flag
        .and_then(LogLevel::parse_str)
        .or_else(|| {
            std::env::var(env_keys::ENV_LOG_LEVEL)
                .ok()
                .and_then(|value| LogLevel::parse_str(&value))
        })
        .or_else(|| {
            std::env::var(env_keys::ENV_LOG)
                .ok()
                .and_then(|value| LogLevel::parse_str(&value))
        })
        .or_else(|| env_diag.then_some(LogLevel::Debug))
        .unwrap_or_else(|| Threshold::ambient().level());
    set_level(selected);
}

/// Whether diagnostic / debug output is active.
#[inline]
pub fn is_diagnostic_mode() -> bool {
    enabled(LogLevel::Debug) || env_diagnostic_mode_cached()
}

/// Whether a record at `level` would be emitted, checked before any formatting happens.
#[inline(always)]
pub fn enabled(level: LogLevel) -> bool {
    level.rank() >= THRESHOLD.load(Ordering::Relaxed)
}

static FILE_SINK: Mutex<Option<RotatingLogSink>> = Mutex::new(None);
static ACTIVE_SUBCOMMAND: Mutex<Option<String>> = Mutex::new(None);

/// Initializes the passive rotating file logger.
pub fn set_file_sink(
    path: PathBuf,
    max_bytes: Option<u64>,
    max_backups: Option<usize>,
) -> Result<(), std::io::Error> {
    let sink = RotatingLogSink::open(path, max_bytes, max_backups)?;
    if let Ok(mut guard) = FILE_SINK.lock() {
        *guard = Some(sink);
        HAS_FILE_SINK.store(true, Ordering::Release);
    }
    Ok(())
}

/// Sets the active subcommand name for correlation in subsequent records.
pub fn set_active_subcommand(subcommand: &str) {
    if let Ok(mut guard) = ACTIVE_SUBCOMMAND.lock() {
        *guard = Some(subcommand.to_string());
    }
}

/// Retrieves the active subcommand name if registered.
pub fn active_subcommand() -> Option<String> {
    ACTIVE_SUBCOMMAND
        .lock()
        .ok()
        .and_then(|guard| guard.clone())
}

/// Writes one diagnostic record to the passive file sink and to stderr if appropriate.
pub fn emit(level: LogLevel, target: &str, message: &str) {
    emit_with((current_threshold(), level), target, message);
}

/// Writes one diagnostic record using lazy [`std::fmt::Arguments`], avoiding formatting when filtered.
pub fn emit_args(level: LogLevel, target: &str, args: std::fmt::Arguments<'_>) {
    emit_with_args(current_threshold(), level, target, args);
}

/// Writes one diagnostic record from lazy arguments, honouring an explicit threshold.
pub fn emit_with_args(
    threshold: Threshold,
    level: LogLevel,
    target: &str,
    args: std::fmt::Arguments<'_>,
) {
    if !threshold.admits(level) {
        return;
    }
    let to_stderr = level >= LogLevel::Warn || is_diagnostic_mode();
    let has_sink = HAS_FILE_SINK.load(Ordering::Acquire);
    if !has_sink && !to_stderr {
        return;
    }
    let formatted: Cow<'_, str> = match args.as_str() {
        Some(literal) => Cow::Borrowed(literal),
        None => Cow::Owned(std::fmt::format(args)),
    };
    dispatch_emit(level, (target, formatted.as_ref()), (has_sink, to_stderr));
}

/// Writes one diagnostic record, honouring an explicit threshold instead of the process one.
///
/// Provided so a caller whose verbosity is not the process's can be tested without configuring a
/// global. That is the only way to assert "a debug record under a warn threshold writes nothing"
/// reliably: with a shared global, a parallel test raising the level makes the assertion pass or
/// fail depending on scheduling rather than on the code.
pub fn emit_with(filter: (Threshold, LogLevel), target: &str, message: &str) {
    let (threshold, level) = filter;
    if !threshold.admits(level) {
        return;
    }
    let to_stderr = level >= LogLevel::Warn || is_diagnostic_mode();
    let has_sink = HAS_FILE_SINK.load(Ordering::Acquire);
    if !has_sink && !to_stderr {
        return;
    }
    dispatch_emit(level, (target, message), (has_sink, to_stderr));
}

fn dispatch_emit(level: LogLevel, payload: (&str, &str), sink_flags: (bool, bool)) {
    let (target, message) = payload;
    let (has_sink, to_stderr) = sink_flags;
    let clean = sanitize_sensitive_tokens(message);
    let (rule_id, _) = split_rule_id(&clean);

    if has_sink {
        write_record_to_sink(level, target, None, &clean, rule_id, None, None);
    }

    if to_stderr {
        eprintln!("taxis[{}] {target}: {clean}", level.as_str());
    }
}

struct SinkWriteMeta<'a> {
    level: LogLevel,
    target: &'a str,
    event: Option<&'a str>,
    clean_message: &'a str,
    rule_id: Option<&'a str>,
    duration_us: Option<u64>,
    attributes: Option<&'a serde_json::Value>,
}

fn write_record_to_sink(
    level: LogLevel,
    target: &str,
    event: Option<&str>,
    clean_message: &str,
    rule_id: Option<&str>,
    duration_us: Option<u64>,
    attributes: Option<&serde_json::Value>,
) {
    write_record_meta(&SinkWriteMeta {
        level,
        target,
        event,
        clean_message,
        rule_id,
        duration_us,
        attributes,
    });
}

fn write_record_meta(meta: &SinkWriteMeta<'_>) {
    let Ok(mut guard) = FILE_SINK.lock() else {
        DROPPED_RECORDS.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let Some(ref mut sink) = *guard else {
        return;
    };
    let mut ts_buf = [0u8; 32];
    let timestamp = format_utc_rfc3339_micros(&mut ts_buf);
    let seq = SEQ_COUNTER.fetch_add(1, Ordering::Relaxed);
    let sub_guard = ACTIVE_SUBCOMMAND.lock().ok();
    let subcommand = sub_guard.as_ref().and_then(|g| g.as_deref());
    let record = BorrowedDiagnosticRecord {
        schema: DIAGNOSTIC_SCHEMA_VERSION,
        seq,
        timestamp,
        level: meta.level.as_upper_str(),
        target: meta.target,
        event: meta.event,
        trace_id: trace_id(),
        pid: std::process::id(),
        edition: Edition::CURRENT.as_str(),
        subcommand,
        duration_us: meta.duration_us,
        message: meta.clean_message,
        rule_id: meta.rule_id,
        attributes: meta.attributes,
    };
    if sink.append_serialized(&record).is_ok() {
        EMITTED_RECORDS.fetch_add(1, Ordering::Relaxed);
    } else {
        DROPPED_RECORDS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Records an explicit structured audit event with optional execution duration (`duration_us`).
pub fn record_event_timed(
    level: LogLevel,
    target: &str,
    event: &str,
    message: &str,
    rule_id: Option<&str>,
    duration_us: Option<u64>,
    attributes: Option<serde_json::Value>,
) {
    let to_stderr = is_diagnostic_mode();
    let has_sink = HAS_FILE_SINK.load(Ordering::Acquire);
    if !has_sink && !to_stderr {
        return;
    }

    let clean = sanitize_sensitive_tokens(message);
    let effective_rule = rule_id.or_else(|| split_rule_id(&clean).0);

    if has_sink {
        write_record_to_sink(
            level,
            target,
            Some(event),
            &clean,
            effective_rule,
            duration_us,
            attributes.as_ref(),
        );
    }

    if to_stderr {
        if let Some(r) = effective_rule {
            eprintln!(
                "taxis[{}] {target} [{event}] [{r}]: {clean}",
                level.as_str()
            );
        } else {
            eprintln!("taxis[{}] {target} [{event}]: {clean}", level.as_str());
        }
    }
}

/// Records an explicit structured audit event to the file sink and terminal (if diagnostic mode is active).
///
/// Unlike [`emit`], this entry point is *not* gated by the severity threshold.
pub fn record_event(
    level: LogLevel,
    target: &str,
    event: &str,
    message: &str,
    rule_id: Option<&str>,
    attributes: Option<serde_json::Value>,
) {
    record_event_timed(level, target, event, message, rule_id, None, attributes);
}

/// RAII execution span recording completion duration into structured diagnostics when dropped.
pub struct DiagnosticSpan {
    target: &'static str,
    event: &'static str,
    started_at: Instant,
    active: bool,
}

impl DiagnosticSpan {
    /// Starts a timed span when `Debug` diagnostics or a file sink are active (zero work otherwise).
    #[must_use]
    pub fn enter(target: &'static str, event: &'static str) -> Self {
        let active = is_diagnostic_mode() || HAS_FILE_SINK.load(Ordering::Acquire);
        Self {
            target,
            event,
            started_at: Instant::now(),
            active,
        }
    }

    /// Elapsed microseconds since span entry.
    #[must_use]
    pub fn elapsed_us(&self) -> u64 {
        u64::try_from(self.started_at.elapsed().as_micros()).unwrap_or(u64::MAX)
    }
}

impl Drop for DiagnosticSpan {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let elapsed_us = self.elapsed_us();
        record_event_timed(
            LogLevel::Debug,
            self.target,
            self.event,
            "span completed",
            None,
            Some(elapsed_us),
            None,
        );
    }
}

/// Emits a trace record when the threshold allows it.
#[macro_export]
macro_rules! diag_trace {
    ($target:expr, $($arg:tt)*) => {
        if $crate::diagnostics::enabled($crate::diagnostics::LogLevel::Trace) {
            $crate::diagnostics::emit_args(
                $crate::diagnostics::LogLevel::Trace,
                $target,
                format_args!($($arg)*),
            );
        }
    };
}

/// Emits a debug record when the threshold allows it.
#[macro_export]
macro_rules! diag_debug {
    ($target:expr, $($arg:tt)*) => {
        if $crate::diagnostics::enabled($crate::diagnostics::LogLevel::Debug) {
            $crate::diagnostics::emit_args(
                $crate::diagnostics::LogLevel::Debug,
                $target,
                format_args!($($arg)*),
            );
        }
    };
}

/// Emits an info record when the threshold allows it.
#[macro_export]
macro_rules! diag_info {
    ($target:expr, $($arg:tt)*) => {
        if $crate::diagnostics::enabled($crate::diagnostics::LogLevel::Info) {
            $crate::diagnostics::emit_args(
                $crate::diagnostics::LogLevel::Info,
                $target,
                format_args!($($arg)*),
            );
        }
    };
}

/// Emits a warning record when the threshold allows it.
#[macro_export]
macro_rules! diag_warn {
    ($target:expr, $($arg:tt)*) => {
        if $crate::diagnostics::enabled($crate::diagnostics::LogLevel::Warn) {
            $crate::diagnostics::emit_args(
                $crate::diagnostics::LogLevel::Warn,
                $target,
                format_args!($($arg)*),
            );
        }
    };
}

/// Emits an error record when the threshold allows it.
#[macro_export]
macro_rules! diag_error {
    ($target:expr, $($arg:tt)*) => {
        if $crate::diagnostics::enabled($crate::diagnostics::LogLevel::Error) {
            $crate::diagnostics::emit_args(
                $crate::diagnostics::LogLevel::Error,
                $target,
                format_args!($($arg)*),
            );
        }
    };
}

/// Guard that serialises tests which mutate the process-wide threshold.
///
/// Process-wide state and parallel tests do not mix: while one test holds the threshold at `Debug`,
/// another asserting "a debug record under a warning threshold is rejected" reads the raised value
/// and fails. The lock is exported rather than declared in each test file so the exclusion is
/// genuinely process-wide; a per-file lock, which is what existed before, only serialises the tests
/// that happen to live in the same file.
///
/// It is a normal function rather than `#[cfg(test)]` because the integration suites live in other
/// crates and cannot see an item gated to this crate's own tests.
pub fn threshold_guard() -> std::sync::MutexGuard<'static, ()> {
    static GUARD: Mutex<()> = Mutex::new(());
    // A poisoned lock means another test panicked while holding it. The state it protected is a
    // single atomic, so recovering is safe and refusing to run would turn one failure into many.
    GUARD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_names_round_trip() {
        for name in ["trace", "debug", "info", "warn", "error", "off"] {
            let parsed = LogLevel::parse_str(name).expect("every documented name must parse");
            assert_eq!(parsed.as_str(), name);
        }
    }

    #[test]
    fn unknown_level_name_is_rejected() {
        assert!(LogLevel::parse_str("verbose").is_none());
        assert!(LogLevel::parse_str("").is_none());
    }

    #[test]
    fn a_threshold_value_gates_lower_severities() {
        // Asserted on the value, not on the process global. This is the property the global
        // threshold has; testing it through the global is what made the assertion depend on
        // whichever other test happened to run at the same time.
        let threshold = Threshold::at(LogLevel::Info);
        assert!(!threshold.admits(LogLevel::Trace));
        assert!(!threshold.admits(LogLevel::Debug));
        assert!(threshold.admits(LogLevel::Info));
        assert!(threshold.admits(LogLevel::Error));
    }

    #[test]
    fn an_off_threshold_admits_nothing() {
        let threshold = Threshold::at(LogLevel::Off);
        for level in [
            LogLevel::Trace,
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
        ] {
            assert!(
                !threshold.admits(level),
                "{level:?} must be silent under off"
            );
        }
    }

    #[test]
    fn the_process_global_still_reports_what_was_set() {
        // The global remains part of the contract, so one test pins it — behind the process-wide
        // guard, which is what makes the pin stable while other tests run in parallel.
        let _guard = threshold_guard();
        let previous = set_level(LogLevel::Debug);
        assert_eq!(level(), LogLevel::Debug);
        assert_eq!(current_threshold(), Threshold::at(LogLevel::Debug));
        assert!(enabled(LogLevel::Debug));
        set_level(previous);
    }

    #[test]
    fn configure_none_resets_sticky_debug_to_ambient_warn() {
        let _guard = threshold_guard();
        let previous = set_level(LogLevel::Debug);
        let env_overrides_present =
            std::env::var_os("TAXIS_LOG").is_some() || read_env_diagnostic_flags();
        if !env_overrides_present {
            configure(Some("debug"));
            assert_eq!(level(), LogLevel::Debug);
            configure(None);
            assert_eq!(level(), LogLevel::Warn);
        }
        set_level(previous);
    }

    #[test]
    fn filtered_log_level_skips_formatting_and_sink_writes() {
        use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

        struct Probe<'a>(&'a AtomicUsize);
        impl std::fmt::Display for Probe<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fetch_add(1, AtomicOrdering::Relaxed);
                f.write_str("probe-payload")
            }
        }

        let format_calls = AtomicUsize::new(0);
        let probe = Probe(&format_calls);
        emit_with_args(
            Threshold::at(LogLevel::Warn),
            LogLevel::Debug,
            "probe_target",
            format_args!("value={probe}"),
        );
        assert_eq!(format_calls.load(AtomicOrdering::Relaxed), 0);

        let _guard = threshold_guard();
        let prev = set_level(LogLevel::Warn);
        crate::diag_trace!("probe_target", "trace={probe}");
        crate::diag_debug!("probe_target", "debug={probe}");
        crate::diag_info!("probe_target", "info={probe}");
        assert_eq!(format_calls.load(AtomicOrdering::Relaxed), 0);

        set_level(LogLevel::Debug);
        assert!(enabled(LogLevel::Debug));
        // Still skips formatting when no file sink is installed and non-diagnostic if Info under Info,
        // or emits when admitted under Debug (is_diagnostic_mode() is true at Debug).
        emit_with_args(
            Threshold::at(LogLevel::Debug),
            LogLevel::Debug,
            "probe_target",
            format_args!("value={probe}"),
        );
        assert_eq!(format_calls.load(AtomicOrdering::Relaxed), 1);
        set_level(prev);
    }

    #[test]
    fn borrowed_record_serializes_to_diagnostic_record_schema() {
        let base = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("target")
            .join("test_tmp")
            .join("fg-diag-test");
        let _ = std::fs::create_dir_all(&base);
        let log_path = base.join(format!("diag_schema_{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&log_path);

        let mut sink = RotatingLogSink::open(log_path.clone(), Some(4096), Some(1)).expect("sink");
        let attrs = serde_json::json!({ "k": 42 });
        let mut ts_buf = [0u8; 32];
        let ts = format_utc_rfc3339_micros(&mut ts_buf);
        let rec = BorrowedDiagnosticRecord {
            schema: DIAGNOSTIC_SCHEMA_VERSION,
            seq: 1,
            timestamp: ts,
            level: LogLevel::Warn.as_upper_str(),
            target: "fg_core::test",
            event: Some("unit_probe"),
            trace_id: "tx-unit-1",
            pid: 99,
            edition: "engineering",
            subcommand: Some("status"),
            duration_us: Some(15),
            message: "FGT-COR-001 probe",
            rule_id: Some("FGT-COR-001"),
            attributes: Some(&attrs),
        };
        sink.append_serialized(&rec).expect("append serialized");

        let line = std::fs::read_to_string(&log_path).expect("read jsonl");
        let parsed: DiagnosticRecord = serde_json::from_str(line.trim()).expect("deserialize");
        assert_eq!(parsed.schema, DIAGNOSTIC_SCHEMA_VERSION);
        assert_eq!(parsed.seq, 1);
        assert_eq!(parsed.duration_us, Some(15));
        assert_eq!(parsed.level, "WARN");
        assert_eq!(parsed.rule_id.as_deref(), Some("FGT-COR-001"));
        assert_eq!(parsed.event.as_deref(), Some("unit_probe"));
        let _ = std::fs::remove_file(&log_path);
    }
}
