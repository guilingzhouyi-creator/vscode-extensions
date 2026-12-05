//! Module: fg-core::diagnostics::sink — Rotating File Log Sink
//! File Path: crates/fg-core/src/diagnostics/sink.rs
//! Architecture Role: Manages persistent JSONL log writing and automated size-capped file rotation.
//! Dependencies & Triggers: Consumed by fg-core::diagnostics.
//! Responsibilities: File append, disk quota protection, and rotation backup maintenance.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;

/// Default maximum log file size before rotation: 1 MiB.
pub const DEFAULT_MAX_LOG_BYTES: u64 = 1024 * 1024;
/// Default maximum number of rotated backups retained.
pub const DEFAULT_MAX_BACKUPS: usize = 2;

/// Rotating file sink that appends lines to a log file and automatically
/// rotates old log files when the capacity ceiling is reached.
pub struct RotatingLogSink {
    file_path: PathBuf,
    max_bytes: u64,
    max_backups: usize,
    current_size: u64,
    rotations: u64,
    writer: Option<BufWriter<File>>,
    line_buf: Vec<u8>,
}

fn env_or_default_max_bytes() -> u64 {
    std::env::var(crate::constants::env::ENV_LOG_MAX_BYTES)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(DEFAULT_MAX_LOG_BYTES, |v| {
            v.clamp(64 * 1024, 256 * 1024 * 1024)
        })
}

fn env_or_default_max_backups() -> usize {
    std::env::var(crate::constants::env::ENV_LOG_MAX_BACKUPS)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map_or(DEFAULT_MAX_BACKUPS, |v| v.min(16))
}

impl RotatingLogSink {
    /// Opens or creates the log file handle metadata at `file_path` lazily without opening a file
    /// until the first diagnostic line is actually written.
    pub fn open(
        file_path: PathBuf,
        max_bytes: Option<u64>,
        max_backups: Option<usize>,
    ) -> Result<Self, std::io::Error> {
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let current_size = fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);
        Ok(Self {
            file_path,
            max_bytes: max_bytes.unwrap_or_else(env_or_default_max_bytes),
            max_backups: max_backups.unwrap_or_else(env_or_default_max_backups),
            current_size,
            rotations: 0,
            writer: None,
            line_buf: Vec::with_capacity(256),
        })
    }

    /// Number of rotations completed by this sink instance.
    #[must_use]
    pub const fn rotations(&self) -> u64 {
        self.rotations
    }

    /// Rotates existing backup files when file size exceeds the ceiling.
    fn rotate_if_needed(&mut self, next_write_len: usize) -> Result<bool, std::io::Error> {
        if self.current_size + (next_write_len as u64) <= self.max_bytes {
            return Ok(false);
        }

        if let Some(mut active) = self.writer.take() {
            let _ = active.flush();
        }

        let base_str = self.file_path.to_string_lossy();
        let mut current_name = String::with_capacity(base_str.len() + 16);
        let mut next_name = String::with_capacity(base_str.len() + 16);
        for idx in (1..=self.max_backups).rev() {
            current_name.clear();
            let _ = write!(current_name, "{base_str}.{idx}");
            let current = PathBuf::from(&current_name);
            if idx == self.max_backups {
                if current.is_file() {
                    let _ = fs::remove_file(&current);
                }
            } else if current.is_file() {
                next_name.clear();
                let _ = write!(next_name, "{base_str}.{}", idx + 1);
                let _ = fs::rename(&current, PathBuf::from(&next_name));
            }
        }
        current_name.clear();
        let _ = write!(current_name, "{base_str}.1");
        if self.file_path.is_file() {
            let _ = fs::rename(&self.file_path, PathBuf::from(&current_name));
        }
        self.current_size = 0;
        self.rotations = self.rotations.saturating_add(1);
        Ok(true)
    }

    /// Appends one serialized record as a JSONL line using the sink's reusable byte buffer.
    pub fn append_serialized<T: serde::Serialize>(
        &mut self,
        record: &T,
    ) -> Result<(), std::io::Error> {
        self.line_buf.clear();
        serde_json::to_writer(&mut self.line_buf, record).map_err(std::io::Error::other)?;
        self.line_buf.push(b'\n');
        self.write_framed_line()
    }

    /// Appends one line to the log file through the persistent buffered handle.
    pub fn append_line(&mut self, line: &str) -> Result<(), std::io::Error> {
        self.line_buf.clear();
        self.line_buf.extend_from_slice(line.as_bytes());
        self.line_buf.push(b'\n');
        self.write_framed_line()
    }

    fn write_framed_line(&mut self) -> Result<(), std::io::Error> {
        let line_bytes_len = self.line_buf.len();
        let _ = self.rotate_if_needed(line_bytes_len);

        if self.writer.is_none() {
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.file_path)?;
            self.writer = Some(BufWriter::new(file));
        }

        if let Some(ref mut writer) = self.writer {
            writer.write_all(&self.line_buf)?;
            writer.flush()?;
            self.current_size += line_bytes_len as u64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotating_file_sink_rotates_on_capacity_exceeded() {
        let base = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("target")
            .join("test_tmp");
        let _ = fs::create_dir_all(&base);
        let tmp = base.join(format!(
            "taxis_sink_test_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create test tmp");
        let log_file = tmp.join("test.jsonl");

        let mut sink =
            RotatingLogSink::open(log_file.clone(), Some(80), Some(2)).expect("open rotating sink");

        sink.append_line("{\"msg\":\"first log line that takes some space 12345\"}")
            .expect("write 1");
        assert!(log_file.is_file());

        sink.append_line("{\"msg\":\"second log line that triggers rotation 67890\"}")
            .expect("write 2");

        let backup_1 = tmp.join("test.jsonl.1");
        assert!(backup_1.is_file(), "backup 1 must exist after rotation");

        let _ = fs::remove_dir_all(&tmp);
    }
}
