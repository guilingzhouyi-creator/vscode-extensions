//! Module: fg-transport — Local Agent High-Speed IPC
//! File Path: crates/fg-transport/src/ipc.rs
//! Architecture Role: Length-prefixed binary frame codec for local autonomous agent loop IPC,
//!   enabling zero-network-overhead coordination between Praxis and Fractal Git engine.
//! Dependencies & Triggers: Consumed by Praxis coordination bridges and local agent daemons.
//! Responsibilities: Encode and decode structured IPC command frames over streaming buffers.
//! Exit Semantics & Design Rationale: Framing uses 4-byte big-endian length prefix; fails closed on malformed frames.
//!
//! Domain Governance Rules: FGT-TRN-001 (transport protocol), FGT-COR-001.

use fg_core::error::{FractalError, FractalResult};
use serde::{Deserialize, Serialize};

use crate::{
    validate_ipc_frame_bounds, IPC_FRAME_HEADER_LEN, MAX_IPC_FRAME_PAYLOAD_BYTES,
    MAX_IPC_FRAME_WIRE_BYTES,
};

/// File entry descriptor carried inside an IPC `Stage` or `Commit` command frame.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IpcStageEntry {
    /// Repository-relative slash-normalized file path.
    pub path: String,
    /// Canonical Git file mode string (`"100644"`, `"100755"`, `"120000"`, `"160000"`).
    pub mode: String,
    /// Optional UTF-8 payload (or submodule commit OID when mode is `"160000"`).
    #[serde(default)]
    pub content: Option<String>,
    /// Optional pre-computed 40-character hexadecimal object identifier.
    #[serde(default)]
    pub oid: Option<String>,
}

/// Structured execution receipt and latency telemetry emitted by the Taxis IPC daemon.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IpcDaemonReceipt {
    /// Executed IPC command label (`"ping"`, `"status"`, `"stage"`, `"commit"`, `"diff_slice"`).
    pub command: String,
    /// Whether the daemon completed the command without error.
    pub ok: bool,
    /// Execution latency measured in microseconds.
    pub latency_us: u64,
    /// Monotonic generation of the hot in-memory `RepoDocument` and `InMemoryIndexTree` snapshot.
    pub cache_generation: u64,
    /// Whether the request was served from the warm in-memory repository cache.
    pub cache_hit: bool,
    /// Resulting root Git tree OID (40-character hex) when applicable.
    #[serde(default)]
    pub tree_oid: Option<String>,
    /// Resulting Git commit OID (40-character hex) when applicable.
    #[serde(default)]
    pub commit_oid: Option<String>,
    /// Target Git reference inspected or advanced by the command.
    #[serde(default)]
    pub target_ref: Option<String>,
    /// Number of staged or diffed entries reported by the operation.
    pub entry_count: usize,
    /// Staged path entries or status lines produced by the command.
    #[serde(default)]
    pub entries: Vec<String>,
    /// Unified diff patch text or human-readable diagnostic summary.
    #[serde(default)]
    pub detail: String,
}

/// High-speed local IPC command envelope.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "payload")]
pub enum IpcMessage {
    Ping {
        timestamp_ms: i64,
    },
    Status {
        #[serde(default)]
        scope_prefix: Option<String>,
    },
    Stage {
        entries: Vec<IpcStageEntry>,
    },
    Commit {
        target_ref: String,
        #[serde(default)]
        parent_oids: Vec<String>,
        #[serde(default)]
        entries: Vec<IpcStageEntry>,
        message: String,
        author_name: String,
        author_email: String,
        #[serde(default)]
        timestamp_sec: Option<i64>,
        #[serde(default)]
        tz_offset: Option<String>,
    },
    DiffSlice {
        #[serde(default)]
        scope_prefix: Option<String>,
        #[serde(default)]
        base_oid: Option<String>,
        #[serde(default)]
        head_oid: Option<String>,
    },
    DaemonReceipt {
        receipt: IpcDaemonReceipt,
    },
    /// Authenticates a persistent local loopback TCP or UDS session using the runtime nonce token.
    HelloAuth {
        token: String,
    },
    /// Triggers asynchronous pure-Rust audit execution inside the persistent daemon scheduler.
    ScheduleAudit {
        #[serde(default)]
        target_ref: Option<String>,
        #[serde(default)]
        force: bool,
    },
    /// Queries runtime status of the daemon's built-in async audit scheduler.
    QueryAuditStatus,
    /// Reports built-in async audit scheduler status and latest sealed metrics.
    AuditStatus {
        active: bool,
        paused: bool,
        queued_jobs: usize,
        #[serde(default)]
        last_review_id: Option<String>,
        #[serde(default)]
        last_tree_oid: Option<String>,
        #[serde(default)]
        last_audit_commit_oid: Option<String>,
        #[serde(default)]
        last_composite_score: Option<f64>,
        #[serde(default)]
        last_decision: Option<String>,
        writes_audit_logs_dir: bool,
    },
    /// Requests the latest materialized evidence, receipt, and AAS JSON from `refs/fractal/audit/...`.
    QueryAuditReport {
        #[serde(default)]
        target_ref: Option<String>,
    },
    /// Carries materialized `AnalysisEvidence`, `TrustedReviewReceipt`, and AAS summary JSON strings.
    AuditReportResponse {
        found: bool,
        #[serde(default)]
        audit_ref: Option<String>,
        #[serde(default)]
        commit_oid: Option<String>,
        #[serde(default)]
        evidence_json: Option<String>,
        #[serde(default)]
        receipt_json: Option<String>,
        #[serde(default)]
        aas_json: Option<String>,
    },
    /// Queries the daemon's OS-native FSMonitor for dirty paths since `since_epoch`.
    QueryFsMonitorDirty {
        #[serde(default)]
        monitor_instance_id: u64,
        since_epoch: u64,
    },
    /// Reports incremental worktree changes observed by the daemon's OS-native FSMonitor.
    FsMonitorDirtyReply {
        active: bool,
        #[serde(default)]
        monitor_instance_id: u64,
        current_epoch: u64,
        full_rescan_required: bool,
        #[serde(default)]
        dirty_paths: Vec<String>,
        #[serde(default)]
        dirty_dirs: Vec<String>,
    },
    /// Resolves a single revision expression against the daemon's warm ODB and ref tables.
    RevParse {
        rev: String,
    },
    /// Evaluates composable revset/fileset queries against the daemon's resident commit-graph and ODB.
    ViewCommits {
        revset: String,
        #[serde(default)]
        fileset: Option<String>,
        limit: usize,
        #[serde(default)]
        ids_only: bool,
    },
}

/// Length-prefixed binary frame encoder/decoder.
pub struct IpcCodec;

impl IpcCodec {
    /// Encodes an IPC message into a 4-byte length-prefixed JSON byte stream.
    ///
    /// # Errors
    ///
    /// Propagates JSON serialization errors and rejects frames exceeding
    /// [`crate::MAX_IPC_FRAME_PAYLOAD_BYTES`].
    pub fn encode(msg: &IpcMessage) -> FractalResult<Vec<u8>> {
        let mut frame = Vec::with_capacity(256);
        frame.extend_from_slice(&[0u8; IPC_FRAME_HEADER_LEN]);
        serde_json::to_writer(&mut frame, msg)?;
        let payload_len = frame.len() - IPC_FRAME_HEADER_LEN;
        let validated_len = validate_ipc_frame_bounds(payload_len)?;
        let len_u32 = u32::try_from(validated_len).map_err(|_| {
            FractalError::ObjectCodec("IPC frame length overflowed u32 header".to_owned())
        })?;
        frame[..IPC_FRAME_HEADER_LEN].copy_from_slice(&len_u32.to_be_bytes());
        Ok(frame)
    }

    /// Decodes a length-prefixed frame from raw bytes.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] if the declared length violates frame bounds, or
    /// [`FractalError::Json`] if the payload is malformed JSON.
    pub fn decode(bytes: &[u8]) -> FractalResult<Option<(IpcMessage, usize)>> {
        if bytes.len() < IPC_FRAME_HEADER_LEN {
            return Ok(None);
        }

        let mut len_bytes = [0u8; IPC_FRAME_HEADER_LEN];
        len_bytes.copy_from_slice(&bytes[..IPC_FRAME_HEADER_LEN]);
        let payload_len = u32::from_be_bytes(len_bytes) as usize;
        let validated_len = validate_ipc_frame_bounds(payload_len)?;

        if bytes.len() < IPC_FRAME_HEADER_LEN + validated_len {
            return Ok(None);
        }

        let msg: IpcMessage = serde_json::from_slice(
            &bytes[IPC_FRAME_HEADER_LEN..IPC_FRAME_HEADER_LEN + validated_len],
        )?;
        Ok(Some((msg, IPC_FRAME_HEADER_LEN + validated_len)))
    }

    /// Decodes all complete length-prefixed frames present in `stream`, returning the messages
    /// and total consumed byte count.
    ///
    /// # Errors
    ///
    /// Propagates frame bound or JSON deserialization errors on any malformed frame.
    pub fn decode_stream(stream: &[u8]) -> FractalResult<(Vec<IpcMessage>, usize)> {
        let mut decoded_frames = Vec::with_capacity(4);
        let mut cursor = 0usize;
        while cursor < stream.len() {
            let Some((message, consumed)) = Self::decode(&stream[cursor..])? else {
                break;
            };
            decoded_frames.push(message);
            cursor += consumed;
        }
        Ok((decoded_frames, cursor))
    }

    /// Reads and decodes one length-prefixed frame from `stream` into `buffer`, failing fast
    /// on declared length bound violations (`> 16 MiB`) or malformed JSON payloads (`FGT-TRN-001`).
    ///
    /// Returns `Ok(None)` on clean EOF or idle socket read timeout when `buffer` has no partial
    /// frame bytes buffered.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] on truncated frames, invalid bounds, or invalid JSON,
    /// and [`FractalError::Io`] on underlying stream read failures.
    pub fn read_bounded_frame<R: std::io::Read>(
        stream: &mut R,
        buffer: &mut Vec<u8>,
    ) -> FractalResult<Option<IpcMessage>> {
        let mut chunk = [0u8; 4096];
        loop {
            if let Some((msg, consumed)) = Self::decode(buffer)? {
                buffer.drain(..consumed);
                return Ok(Some(msg));
            }
            let to_read = if buffer.len() >= IPC_FRAME_HEADER_LEN {
                let mut len_bytes = [0u8; IPC_FRAME_HEADER_LEN];
                len_bytes.copy_from_slice(&buffer[..IPC_FRAME_HEADER_LEN]);
                let declared_total = IPC_FRAME_HEADER_LEN + u32::from_be_bytes(len_bytes) as usize;
                let missing = declared_total.saturating_sub(buffer.len());
                if missing > 0 && buffer.capacity() < declared_total {
                    buffer.reserve(missing);
                }
                missing.clamp(1, chunk.len())
            } else {
                chunk.len()
            };
            match stream.read(&mut chunk[..to_read]) {
                Ok(0) => {
                    return if buffer.is_empty() {
                        Ok(None)
                    } else {
                        Err(err_truncated_ipc_frame())
                    };
                }
                Ok(count) => {
                    if buffer.len().saturating_add(count) > MAX_IPC_FRAME_WIRE_BYTES {
                        return Err(err_ipc_wire_ceiling());
                    }
                    buffer.extend_from_slice(&chunk[..count]);
                }
                Err(io_err) if io_err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(io_err)
                    if matches!(
                        io_err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return if buffer.is_empty() {
                        Ok(None)
                    } else {
                        Err(FractalError::Io(io_err))
                    };
                }
                Err(io_err) => return Err(FractalError::Io(io_err)),
            }
        }
    }
}

fn err_truncated_ipc_frame() -> FractalError {
    FractalError::ObjectCodec(String::from("truncated IPC frame before stream EOF"))
}

fn err_ipc_wire_ceiling() -> FractalError {
    FractalError::ObjectCodec(format!(
        "IPC frame exceeded {MAX_IPC_FRAME_PAYLOAD_BYTES} byte payload ceiling"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_audit_and_auth_frames_round_trip() {
        let frames = [
            IpcMessage::HelloAuth {
                token: String::from("0123abcd"),
            },
            IpcMessage::ScheduleAudit {
                target_ref: Some(String::from("refs/heads/main")),
                force: true,
            },
            IpcMessage::QueryAuditStatus,
            IpcMessage::AuditStatus {
                active: true,
                paused: false,
                queued_jobs: 1,
                last_review_id: Some(String::from("rev-001")),
                last_tree_oid: Some(String::from("1111111111111111111111111111111111111111")),
                last_audit_commit_oid: Some(String::from(
                    "2222222222222222222222222222222222222222",
                )),
                last_composite_score: Some(98.45),
                last_decision: Some(String::from("approved")),
                writes_audit_logs_dir: false,
            },
            IpcMessage::QueryAuditReport {
                target_ref: Some(String::from("refs/fractal/audit/trunk")),
            },
            IpcMessage::AuditReportResponse {
                found: true,
                audit_ref: Some(String::from("refs/fractal/audit/trunk")),
                commit_oid: Some(String::from("3333333333333333333333333333333333333333")),
                evidence_json: Some(String::from("{}")),
                receipt_json: Some(String::from("{}")),
                aas_json: Some(String::from("{}")),
            },
        ];

        for msg in &frames {
            let encoded = IpcCodec::encode(msg).expect("encode audit frame");
            let (decoded, consumed) = IpcCodec::decode(&encoded)
                .expect("decode audit frame")
                .expect("complete frame");
            assert_eq!(consumed, encoded.len());
            assert_eq!(&decoded, msg);
        }
    }

    #[test]
    fn read_bounded_frame_fails_fast_on_oversized_header_and_bad_json() {
        let oversized_len = u32::try_from(MAX_IPC_FRAME_PAYLOAD_BYTES + 1).expect("u32");
        let mut oversized_wire = Vec::new();
        oversized_wire.extend_from_slice(&oversized_len.to_be_bytes());
        oversized_wire.extend_from_slice(b"{}");
        let mut cursor_over = std::io::Cursor::new(oversized_wire);
        let mut buf_over = Vec::new();
        assert!(IpcCodec::read_bounded_frame(&mut cursor_over, &mut buf_over).is_err());

        let mut bad_json_wire = Vec::new();
        bad_json_wire.extend_from_slice(&4u32.to_be_bytes());
        bad_json_wire.extend_from_slice(b"{bad");
        let mut cursor_bad = std::io::Cursor::new(bad_json_wire);
        let mut buf_bad = Vec::new();
        assert!(IpcCodec::read_bounded_frame(&mut cursor_bad, &mut buf_bad).is_err());

        let mut multi_wire = IpcCodec::encode(&IpcMessage::QueryAuditStatus).expect("encode 1");
        multi_wire.extend_from_slice(
            &IpcCodec::encode(&IpcMessage::Ping { timestamp_ms: 9 }).expect("encode 2"),
        );
        let mut cursor_ok = std::io::Cursor::new(multi_wire);
        let mut buf_ok = Vec::new();
        assert_eq!(
            IpcCodec::read_bounded_frame(&mut cursor_ok, &mut buf_ok).expect("frame 1"),
            Some(IpcMessage::QueryAuditStatus)
        );
        assert_eq!(
            IpcCodec::read_bounded_frame(&mut cursor_ok, &mut buf_ok).expect("frame 2"),
            Some(IpcMessage::Ping { timestamp_ms: 9 })
        );
        assert_eq!(
            IpcCodec::read_bounded_frame(&mut cursor_ok, &mut buf_ok).expect("eof"),
            None
        );
    }

    #[test]
    fn read_bounded_frame_handles_pipelined_frame_near_ceiling() {
        let large_msg = IpcMessage::HelloAuth {
            token: "a".repeat(MAX_IPC_FRAME_PAYLOAD_BYTES - 128),
        };
        let encoded_large = IpcCodec::encode(&large_msg).expect("encode large frame");
        assert!(
            encoded_large.len() > MAX_IPC_FRAME_WIRE_BYTES - 1024
                && encoded_large.len() <= MAX_IPC_FRAME_WIRE_BYTES
        );
        let follow_msg = IpcMessage::Ping { timestamp_ms: 42 };
        let encoded_follow = IpcCodec::encode(&follow_msg).expect("encode follow frame");

        let mut wire = Vec::with_capacity(encoded_large.len() + encoded_follow.len());
        wire.extend_from_slice(&encoded_large);
        wire.extend_from_slice(&encoded_follow);

        let mut cursor = std::io::Cursor::new(wire);
        let mut buf = Vec::new();
        assert_eq!(
            IpcCodec::read_bounded_frame(&mut cursor, &mut buf).expect("decode large frame"),
            Some(large_msg)
        );
        assert_eq!(
            IpcCodec::read_bounded_frame(&mut cursor, &mut buf).expect("decode pipelined frame"),
            Some(follow_msg)
        );
        assert_eq!(
            IpcCodec::read_bounded_frame(&mut cursor, &mut buf).expect("eof"),
            None
        );
    }

    #[test]
    fn ipc_fsmonitor_dirty_frames_round_trip() {
        let frames = [
            IpcMessage::QueryFsMonitorDirty {
                monitor_instance_id: 9001,
                since_epoch: 42,
            },
            IpcMessage::FsMonitorDirtyReply {
                active: true,
                monitor_instance_id: 9001,
                current_epoch: 45,
                full_rescan_required: false,
                dirty_paths: vec![String::from("src/lib.rs"), String::from("README.md")],
                dirty_dirs: vec![String::from("src")],
            },
            IpcMessage::FsMonitorDirtyReply {
                active: false,
                monitor_instance_id: 0,
                current_epoch: 0,
                full_rescan_required: true,
                dirty_paths: Vec::new(),
                dirty_dirs: Vec::new(),
            },
        ];

        for msg in &frames {
            let encoded = IpcCodec::encode(msg).expect("encode fsmonitor frame");
            let (decoded, consumed) = IpcCodec::decode(&encoded)
                .expect("decode fsmonitor frame")
                .expect("complete fsmonitor frame");
            assert_eq!(consumed, encoded.len());
            assert_eq!(&decoded, msg);
        }

        let compact_query = br#"{"type":"QueryFsMonitorDirty","payload":{"since_epoch":7}}"#;
        let parsed_query: IpcMessage =
            serde_json::from_slice(compact_query).expect("deserialize default monitor_instance_id");
        assert_eq!(
            parsed_query,
            IpcMessage::QueryFsMonitorDirty {
                monitor_instance_id: 0,
                since_epoch: 7,
            }
        );

        let compact_json = br#"{"type":"FsMonitorDirtyReply","payload":{"active":true,"current_epoch":7,"full_rescan_required":false}}"#;
        let parsed: IpcMessage =
            serde_json::from_slice(compact_json).expect("deserialize default vec fields");
        assert_eq!(
            parsed,
            IpcMessage::FsMonitorDirtyReply {
                active: true,
                monitor_instance_id: 0,
                current_epoch: 7,
                full_rescan_required: false,
                dirty_paths: Vec::new(),
                dirty_dirs: Vec::new(),
            }
        );
    }
}
