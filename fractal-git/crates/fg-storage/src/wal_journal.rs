//! Module: fg-storage — Crash-Safe Write-Ahead Log Journal
//! File Path: crates/fg-storage/src/wal_journal.rs
//! Architecture Role: Append-only transaction journal providing crash recovery and idempotency for
//!   uncommitted staging transactions before atomic commit materialization.
//! Dependencies & Triggers: Written by every staging mutation; replayed on open after a crash.
//! Responsibilities: Append framed records, replay them in order, and truncate after a successful
//!   checkpoint.
//! Exit Semantics & Design Rationale:
//!   - Records are length-and-CRC framed binary blobs, not JSON lines. A JSON line has no length
//!     prefix, so a torn final write is indistinguishable from a valid record that happens to end
//!     at the file boundary; the frame's `record_len` makes that difference explicit.
//!   - A torn tail is discarded, not treated as corruption. The whole point of a write-ahead log is
//!     that the last record may be incomplete; refusing to open the journal after a crash would
//!     make the journal useless exactly when it matters. Damage in a *complete* record is still an
//!     error, because that cannot be explained by a torn write.
//!   - Every record is `fsync`ed before `append` returns. Buffering would let a crash lose a
//!     transaction the caller was already told had been recorded.
//!   - The frame carries a magic word so a JSON file from an older build is rejected outright
//!     rather than being parsed as binary garbage.
//!
//! Domain Governance Rules: FGT-STO-001 (crash-safe WAL journal), FGT-COR-001.

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_native::checksum::crc32c;
use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

thread_local! {
    static WAL_FRAME_SCRATCH: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(4096));
}

/// Maximum scratch capacity retained in thread-local WAL frame buffer after large batches.
const WAL_MAX_RETAINED_SCRATCH: usize = 64 * 1024;

/// Frame magic, ASCII `TAXW`.
pub const WAL_MAGIC: [u8; 4] = *b"TAXW";

/// Frame header width: magic (4) + record length (4) + record CRC32C (4).
pub const WAL_FRAME_HEADER_LEN: usize = 12;

/// Structural ceiling on a single record, guarding allocation against a forged length.
pub const WAL_MAX_RECORD_LEN: usize = 1 << 20;

/// One transactional operation recorded in the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalRecord {
    /// Marks the start of a transaction.
    BeginTx {
        /// Transaction identifier, unique within the journal.
        tx_id: String,
        /// Wall-clock timestamp in milliseconds since the Unix epoch.
        timestamp_ms: i64,
    },
    /// Records that one path was staged at one object id.
    StageFile {
        /// Transaction the staging belongs to.
        tx_id: String,
        /// Worktree-relative path.
        path: String,
        /// Object the path now resolves to.
        oid: Oid,
    },
    /// Records that a reference was advanced.
    UpdateRef {
        /// Transaction the update belongs to.
        tx_id: String,
        /// Fully qualified reference name.
        git_ref: String,
        /// Object the reference now points at.
        new_oid: Oid,
    },
    /// Marks a transaction as durably committed.
    CommitTx {
        /// Transaction identifier.
        tx_id: String,
        /// Commit object the transaction produced.
        commit_oid: Oid,
    },
    /// Marks a transaction as abandoned.
    AbortTx {
        /// Transaction identifier.
        tx_id: String,
        /// Human-facing reason the transaction was abandoned.
        reason: String,
    },
}

/// Discriminant byte for each record kind.
const KIND_BEGIN_TX: u8 = 0;
const KIND_STAGE_FILE: u8 = 1;
const KIND_UPDATE_REF: u8 = 2;
const KIND_COMMIT_TX: u8 = 3;
const KIND_ABORT_TX: u8 = 4;

fn push_sha1_oid(target: &mut Vec<u8>, oid: &Oid) -> FractalResult<()> {
    let sha1 = oid.as_sha1_bytes().ok_or_else(|| {
        FractalError::ObjectCodec(format!(
            "WAL records only support 20-byte SHA-1 OIDs, got {}",
            oid.algorithm().as_str()
        ))
    })?;
    target.extend_from_slice(sha1);
    Ok(())
}

impl WalRecord {
    /// Appends the canonical byte body of this record onto `body`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] when a field exceeds the frame ceiling or carries an
    /// interior NUL, or [`FractalError::ObjectCodec`] when an OID is not SHA-1.
    fn encode_body_into(&self, body: &mut Vec<u8>) -> FractalResult<()> {
        match self {
            Self::BeginTx {
                tx_id,
                timestamp_ms,
            } => {
                body.push(KIND_BEGIN_TX);
                push_string(body, tx_id)?;
                body.extend_from_slice(&timestamp_ms.to_le_bytes());
            }
            Self::StageFile { tx_id, path, oid } => {
                body.push(KIND_STAGE_FILE);
                push_string(body, tx_id)?;
                push_string(body, path)?;
                push_sha1_oid(body, oid)?;
            }
            Self::UpdateRef {
                tx_id,
                git_ref,
                new_oid,
            } => {
                body.push(KIND_UPDATE_REF);
                push_string(body, tx_id)?;
                push_string(body, git_ref)?;
                push_sha1_oid(body, new_oid)?;
            }
            Self::CommitTx { tx_id, commit_oid } => {
                body.push(KIND_COMMIT_TX);
                push_string(body, tx_id)?;
                push_sha1_oid(body, commit_oid)?;
            }
            Self::AbortTx { tx_id, reason } => {
                body.push(KIND_ABORT_TX);
                push_string(body, tx_id)?;
                push_string(body, reason)?;
            }
        }
        Ok(())
    }

    /// Rebuilds a record from its canonical byte body.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] when the body is truncated, carries an unknown kind,
    /// or contains invalid UTF-8.
    fn from_body(body: &[u8]) -> FractalResult<Self> {
        let mut cursor = BodyCursor::new(body);
        let kind = cursor.read_u8()?;
        let record = match kind {
            KIND_BEGIN_TX => Self::BeginTx {
                tx_id: cursor.read_string()?,
                timestamp_ms: cursor.read_i64()?,
            },
            KIND_STAGE_FILE => Self::StageFile {
                tx_id: cursor.read_string()?,
                path: cursor.read_string()?,
                oid: cursor.read_oid()?,
            },
            KIND_UPDATE_REF => Self::UpdateRef {
                tx_id: cursor.read_string()?,
                git_ref: cursor.read_string()?,
                new_oid: cursor.read_oid()?,
            },
            KIND_COMMIT_TX => Self::CommitTx {
                tx_id: cursor.read_string()?,
                commit_oid: cursor.read_oid()?,
            },
            KIND_ABORT_TX => Self::AbortTx {
                tx_id: cursor.read_string()?,
                reason: cursor.read_string()?,
            },
            other => {
                return Err(FractalError::CorruptStore(format!(
                    "WAL record carries unknown kind {other}"
                )))
            }
        };
        cursor.expect_exhausted()?;
        Ok(record)
    }
}

/// Appends a `u16`-length-prefixed UTF-8 string.
///
/// # Errors
///
/// Returns [`FractalError::CorruptStore`] when the text contains a NUL or exceeds the ceiling.
fn push_string(target: &mut Vec<u8>, value: &str) -> FractalResult<()> {
    if fg_core::contains_zero_byte_simd(value.as_bytes()) {
        return Err(FractalError::CorruptStore(
            "WAL string field contains an interior NUL".into(),
        ));
    }
    let length = value.len();
    if length > u16::MAX as usize {
        return Err(FractalError::CorruptStore(format!(
            "WAL string field of {length} bytes exceeds the 16-bit length prefix"
        )));
    }
    target.extend_from_slice(&(length as u16).to_le_bytes());
    target.extend_from_slice(value.as_bytes());
    Ok(())
}

/// Bounds-checked cursor over a record body.
struct BodyCursor<'a> {
    body: &'a [u8],
    offset: usize,
}

impl<'a> BodyCursor<'a> {
    const fn new(body: &'a [u8]) -> Self {
        Self { body, offset: 0 }
    }

    fn take(&mut self, length: usize) -> FractalResult<&'a [u8]> {
        let end = self.offset.saturating_add(length);
        let slice = self.body.get(self.offset..end).ok_or_else(|| {
            FractalError::CorruptStore(format!(
                "WAL record body truncated: needed {length} bytes at offset {}, {} available",
                self.offset,
                self.body.len().saturating_sub(self.offset)
            ))
        })?;
        self.offset = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> FractalResult<u8> {
        Ok(self.take(1)?[0])
    }

    fn read_i64(&mut self) -> FractalResult<i64> {
        let slice = self.take(8)?;
        let mut word = [0u8; 8];
        word.copy_from_slice(slice);
        Ok(i64::from_le_bytes(word))
    }

    fn read_oid(&mut self) -> FractalResult<Oid> {
        let slice = self.take(20)?;
        let mut raw = [0u8; 20];
        raw.copy_from_slice(slice);
        Ok(Oid::from_bytes(raw))
    }

    fn read_string(&mut self) -> FractalResult<String> {
        let length_prefix = self.take(2)?;
        let length = u16::from_le_bytes([length_prefix[0], length_prefix[1]]) as usize;
        let slice = self.take(length)?;
        std::str::from_utf8(slice)
            .map(str::to_owned)
            .map_err(|utf_err| {
                FractalError::CorruptStore(format!("WAL string field is not UTF-8: {utf_err}"))
            })
    }

    fn expect_exhausted(&self) -> FractalResult<()> {
        if self.offset == self.body.len() {
            Ok(())
        } else {
            Err(FractalError::CorruptStore(format!(
                "WAL record body has {} unexplained trailing bytes",
                self.body.len() - self.offset
            )))
        }
    }
}

/// Outcome of replaying a journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalReplay {
    /// Records that were read intact, in chronological order.
    pub records: Vec<WalRecord>,
    /// Number of trailing bytes discarded as a torn write.
    pub discarded_tail_bytes: usize,
}

impl WalReplay {
    /// Reports whether the journal had to discard an incomplete trailing record.
    pub const fn had_torn_tail(&self) -> bool {
        self.discarded_tail_bytes > 0
    }
}

/// Append-only WAL journal manager.
pub struct WalJournal {
    journal_path: PathBuf,
    append_file: Mutex<Option<File>>,
}

impl WalJournal {
    /// Opens or creates a WAL journal at `journal_path`.
    ///
    /// # Errors
    ///
    /// Propagates directory-creation and I/O failures.
    pub fn open(journal_path: impl Into<PathBuf>) -> FractalResult<Self> {
        let path = journal_path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(Self {
            journal_path: path,
            append_file: Mutex::new(None),
        })
    }

    /// Returns the journal file path.
    pub fn path(&self) -> &Path {
        &self.journal_path
    }

    /// Appends one framed record into `frame_buf`, returning its payload byte length.
    fn encode_frame_into(record: &WalRecord, frame_buf: &mut Vec<u8>) -> FractalResult<usize> {
        let frame_start = frame_buf.len();
        frame_buf.extend_from_slice(&[0u8; WAL_FRAME_HEADER_LEN]);
        let body_start = frame_start + WAL_FRAME_HEADER_LEN;
        if let Err(err) = record.encode_body_into(frame_buf) {
            frame_buf.truncate(frame_start);
            return Err(err);
        }
        let body_len = frame_buf.len() - body_start;
        if body_len > WAL_MAX_RECORD_LEN {
            frame_buf.truncate(frame_start);
            return Err(FractalError::CorruptStore(format!(
                "WAL record of {body_len} bytes exceeds the {WAL_MAX_RECORD_LEN}-byte ceiling"
            )));
        }
        let crc = crc32c(&frame_buf[body_start..]);
        frame_buf[frame_start..frame_start + 4].copy_from_slice(&WAL_MAGIC);
        frame_buf[frame_start + 4..frame_start + 8]
            .copy_from_slice(&(body_len as u32).to_le_bytes());
        frame_buf[frame_start + 8..frame_start + 12].copy_from_slice(&crc.to_le_bytes());
        Ok(body_len)
    }

    /// Writes assembled frame buffer using the cached append descriptor and `sync_all`.
    fn flush_frame_buffer(&self, frame_buf: &[u8]) -> FractalResult<()> {
        let mut guard = self
            .append_file
            .lock()
            .map_err(|_| FractalError::CorruptStore("WAL append file mutex poisoned".into()))?;
        if guard.is_none() {
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.journal_path)?;
            *guard = Some(file);
        }
        let Some(file) = guard.as_mut() else {
            return Err(FractalError::CorruptStore(
                "WAL append file handle unavailable".into(),
            ));
        };

        if let Err(err) = file.write_all(frame_buf).and_then(|()| file.sync_all()) {
            *guard = None;
            return Err(FractalError::Io(err));
        }
        Ok(())
    }

    /// Appends one framed record and flushes it to durable storage.
    ///
    /// # Errors
    ///
    /// Propagates record-encoding and I/O failures.
    pub fn append(&self, record: &WalRecord) -> FractalResult<()> {
        WAL_FRAME_SCRATCH.with(|cell| {
            let mut frame_buf = cell.borrow_mut();
            frame_buf.clear();
            let body_len = Self::encode_frame_into(record, &mut frame_buf)?;
            self.flush_frame_buffer(&frame_buf)?;
            if frame_buf.capacity() > WAL_MAX_RETAINED_SCRATCH {
                frame_buf.clear();
                frame_buf.shrink_to(WAL_MAX_RETAINED_SCRATCH);
            }
            fg_core::diag_trace!(
                "fg_storage::wal",
                "wal append fsynced {} bytes at {}",
                body_len,
                self.journal_path.display()
            );
            Ok(())
        })
    }

    /// Appends a batch of framed records in a single contiguous write and `sync_all`.
    ///
    /// Every record is encoded and validated before touching the file so an invalid entry never
    /// leaves a partial batch on disk, while preserving exact per-record torn-tail framing.
    ///
    /// # Errors
    ///
    /// Propagates record-encoding and I/O failures.
    pub fn append_batch(&self, records: &[WalRecord]) -> FractalResult<()> {
        if records.is_empty() {
            return Ok(());
        }
        WAL_FRAME_SCRATCH.with(|cell| {
            let mut frame_buf = cell.borrow_mut();
            frame_buf.clear();
            for record in records {
                Self::encode_frame_into(record, &mut frame_buf)?;
            }
            let total_bytes = frame_buf.len();
            self.flush_frame_buffer(&frame_buf)?;
            if frame_buf.capacity() > WAL_MAX_RETAINED_SCRATCH {
                frame_buf.clear();
                frame_buf.shrink_to(WAL_MAX_RETAINED_SCRATCH);
            }
            fg_core::diag_trace!(
                "fg_storage::wal",
                "wal append_batch fsynced {} records ({} bytes) at {}",
                records.len(),
                total_bytes,
                self.journal_path.display()
            );
            Ok(())
        })
    }

    /// Replays every intact record in chronological order.
    ///
    /// A torn final record is discarded and reported through [`WalReplay::discarded_tail_bytes`];
    /// damage inside a complete record is an error, because a torn write cannot explain it.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] when the file does not start with the frame magic, when
    /// a complete record fails its CRC, or when a record body cannot be decoded.
    pub fn replay(&self) -> FractalResult<WalReplay> {
        if !self.journal_path.exists() {
            return Ok(WalReplay {
                records: Vec::new(),
                discarded_tail_bytes: 0,
            });
        }

        let bytes = std::fs::read(&self.journal_path)?;
        if bytes.is_empty() {
            return Ok(WalReplay {
                records: Vec::new(),
                discarded_tail_bytes: 0,
            });
        }
        if bytes.len() < WAL_MAGIC.len() {
            if WAL_MAGIC.starts_with(&bytes) {
                return Ok(WalReplay {
                    records: Vec::new(),
                    discarded_tail_bytes: bytes.len(),
                });
            }
            return Err(FractalError::CorruptStore(
                "WAL journal does not start with the TAXW frame magic".into(),
            ));
        }
        if bytes[..WAL_MAGIC.len()] != WAL_MAGIC {
            return Err(FractalError::CorruptStore(
                "WAL journal does not start with the TAXW frame magic".into(),
            ));
        }

        let mut records = Vec::new();
        let mut cursor = 0usize;

        while cursor < bytes.len() {
            let remaining = bytes.len() - cursor;
            if remaining < WAL_FRAME_HEADER_LEN {
                return Ok(WalReplay {
                    records,
                    discarded_tail_bytes: remaining,
                });
            }

            let header = &bytes[cursor..cursor + WAL_FRAME_HEADER_LEN];
            if header[..4] != WAL_MAGIC {
                return Err(FractalError::CorruptStore(format!(
                    "WAL frame magic mismatch at offset {cursor}"
                )));
            }

            let body_len =
                u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
            if body_len > WAL_MAX_RECORD_LEN {
                return Err(FractalError::CorruptStore(format!(
                    "WAL frame at offset {cursor} declares {body_len} bytes, above the ceiling"
                )));
            }

            let body_start = cursor + WAL_FRAME_HEADER_LEN;
            let body_end = body_start.saturating_add(body_len);
            if body_end > bytes.len() {
                let discarded = bytes.len() - cursor;
                // A discarded tail is the normal shape of a crash mid-append, not damage. Recording
                // the byte count is what lets an operator tell "we lost the last write" apart from
                // "we lost nothing", which is the first question asked after a crash.
                fg_core::diag_warn!(
                    "fg_storage::wal",
                    "wal replay discarded a torn tail of {} bytes at offset {}",
                    discarded,
                    cursor
                );
                return Ok(WalReplay {
                    records,
                    discarded_tail_bytes: discarded,
                });
            }

            let stored_crc = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
            let body = &bytes[body_start..body_end];
            if crc32c(body) != stored_crc {
                return Err(FractalError::CorruptStore(format!(
                    "WAL frame at offset {cursor} fails its CRC: the record is complete but altered"
                )));
            }

            records.push(WalRecord::from_body(body)?);
            cursor = body_end;
        }

        Ok(WalReplay {
            records,
            discarded_tail_bytes: 0,
        })
    }

    /// Reads every intact record, discarding a torn tail.
    ///
    /// # Errors
    ///
    /// Same failure set as [`WalJournal::replay`].
    pub fn read_all(&self) -> FractalResult<Vec<WalRecord>> {
        Ok(self.replay()?.records)
    }

    /// Closes any cached append handle and removes the journal after a successful checkpoint.
    ///
    /// # Errors
    ///
    /// Propagates removal failures other than absence.
    pub fn checkpoint(&self) -> FractalResult<()> {
        let mut guard = self
            .append_file
            .lock()
            .map_err(|_| FractalError::CorruptStore("WAL append file mutex poisoned".into()))?;
        *guard = None;
        match std::fs::remove_file(&self.journal_path) {
            Ok(()) => Ok(()),
            Err(remove_err) if remove_err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(remove_err) => Err(FractalError::Io(remove_err)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use fg_core::models::Oid;

    use super::{crc32c, WalJournal, WalRecord, WAL_MAGIC};

    static SCRATCH: AtomicU64 = AtomicU64::new(0);

    fn scratch_path(label: &str) -> std::path::PathBuf {
        let sequence = SCRATCH.fetch_add(1, Ordering::Relaxed);
        let base = std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("."))
            .join("target")
            .join("test_tmp")
            .join("fg-storage-wal");
        let _ = std::fs::create_dir_all(&base);
        base.join(format!("{label}-{}-{sequence}.wal", std::process::id()))
    }

    fn oid_from(seed: u8) -> Oid {
        let mut raw = [0u8; 20];
        raw[0] = seed;
        Oid::from_bytes(raw)
    }

    #[test]
    fn crc32c_matches_the_standard_check_value() {
        // The journal consumes the shared container-layer primitive rather than a private copy, so
        // this assertion pins the value the frame writer actually emits.
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn every_record_kind_round_trips() {
        let records = vec![
            WalRecord::BeginTx {
                tx_id: "tx-1".to_owned(),
                timestamp_ms: 1_700_000_000_000,
            },
            WalRecord::StageFile {
                tx_id: "tx-1".to_owned(),
                path: "src/lib.rs".to_owned(),
                oid: oid_from(0x11),
            },
            WalRecord::UpdateRef {
                tx_id: "tx-1".to_owned(),
                git_ref: "refs/heads/main".to_owned(),
                new_oid: oid_from(0x22),
            },
            WalRecord::CommitTx {
                tx_id: "tx-1".to_owned(),
                commit_oid: oid_from(0x33),
            },
            WalRecord::AbortTx {
                tx_id: "tx-2".to_owned(),
                reason: "merge conflict".to_owned(),
            },
        ];

        let path = scratch_path("roundtrip");
        let journal = WalJournal::open(&path).expect("open");
        for record in &records {
            journal.append(record).expect("append");
        }

        let replayed = journal.replay().expect("replay");
        assert_eq!(replayed.records, records);
        assert!(!replayed.had_torn_tail());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn empty_journal_replays_to_nothing() {
        let path = scratch_path("empty");
        let journal = WalJournal::open(&path).expect("open");
        assert!(journal.read_all().expect("read").is_empty());
    }

    #[test]
    fn torn_tail_is_discarded_not_fatal() {
        let path = scratch_path("torn");
        let journal = WalJournal::open(&path).expect("open");
        journal
            .append(&WalRecord::BeginTx {
                tx_id: "tx-1".to_owned(),
                timestamp_ms: 1,
            })
            .expect("append");

        // Simulate a crash mid-write: append a header with no body.
        let mut bytes = std::fs::read(&path).expect("read");
        bytes.extend_from_slice(&WAL_MAGIC);
        bytes.extend_from_slice(&64u32.to_le_bytes());
        std::fs::write(&path, &bytes).expect("write");

        let replayed = journal.replay().expect("replay");
        assert_eq!(replayed.records.len(), 1);
        assert!(replayed.had_torn_tail());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn altered_complete_record_is_rejected() {
        let path = scratch_path("altered");
        let journal = WalJournal::open(&path).expect("open");
        journal
            .append(&WalRecord::BeginTx {
                tx_id: "tx-1".to_owned(),
                timestamp_ms: 1,
            })
            .expect("append");

        let mut bytes = std::fs::read(&path).expect("read");
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        std::fs::write(&path, &bytes).expect("write");

        let error = journal.replay().expect_err("altered record must fail");
        assert!(
            error.to_string().contains("CRC"),
            "error must name the CRC: {error}"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn non_wal_file_is_rejected() {
        let path = scratch_path("json");
        std::fs::write(&path, b"{\"op\":\"BeginTx\"}\n").expect("write");
        let journal = WalJournal::open(&path).expect("open");
        assert!(journal.replay().is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn checkpoint_removes_the_journal() {
        let path = scratch_path("checkpoint");
        let journal = WalJournal::open(&path).expect("open");
        journal
            .append(&WalRecord::BeginTx {
                tx_id: "tx-1".to_owned(),
                timestamp_ms: 1,
            })
            .expect("append");
        journal.checkpoint().expect("checkpoint");
        assert!(!path.exists());
    }

    #[test]
    fn interior_nul_is_rejected() {
        let path = scratch_path("nul");
        let journal = WalJournal::open(&path).expect("open");
        let error = journal
            .append(&WalRecord::AbortTx {
                tx_id: "tx\0bad".to_owned(),
                reason: "x".to_owned(),
            })
            .expect_err("interior NUL must fail");
        assert!(error.to_string().contains("NUL"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn append_batch_roundtrips_and_validates_atomically() {
        let path = scratch_path("batch");
        let journal = WalJournal::open(&path).expect("open");
        journal.append_batch(&[]).expect("empty batch succeeds");
        assert!(!path.exists(), "empty batch must not create journal file");

        let batch = vec![
            WalRecord::BeginTx {
                tx_id: "tx-b".to_owned(),
                timestamp_ms: 42,
            },
            WalRecord::StageFile {
                tx_id: "tx-b".to_owned(),
                path: "src/main.rs".to_owned(),
                oid: oid_from(0x44),
            },
            WalRecord::CommitTx {
                tx_id: "tx-b".to_owned(),
                commit_oid: oid_from(0x55),
            },
        ];
        journal.append_batch(&batch).expect("append batch");
        assert_eq!(journal.read_all().expect("replay"), batch);

        let invalid_batch = vec![
            WalRecord::BeginTx {
                tx_id: "tx-c".to_owned(),
                timestamp_ms: 43,
            },
            WalRecord::AbortTx {
                tx_id: "tx\0bad".to_owned(),
                reason: "bad".to_owned(),
            },
        ];
        assert!(journal.append_batch(&invalid_batch).is_err());
        assert_eq!(journal.read_all().expect("unchanged"), batch);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rejects_non_sha1_oids_without_truncating() {
        let path = scratch_path("non_sha1");
        let journal = WalJournal::open(&path).expect("open");
        let sha256_record = WalRecord::StageFile {
            tx_id: "tx-s256".to_owned(),
            path: "a.rs".to_owned(),
            oid: Oid::from_sha256([0xAB; 32]),
        };
        assert!(journal.append(&sha256_record).is_err());

        let sm3_record = WalRecord::CommitTx {
            tx_id: "tx-sm3".to_owned(),
            commit_oid: Oid::from_sm3([0xCD; 32]),
        };
        assert!(journal.append(&sm3_record).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn torn_leading_header_replays_cleanly_without_error() {
        for partial in [
            b"T".as_slice(),
            b"TA".as_slice(),
            b"TAX".as_slice(),
            b"TAXW\x10\x00".as_slice(),
        ] {
            let path = scratch_path("torn_head");
            std::fs::write(&path, partial).expect("write partial");
            let journal = WalJournal::open(&path).expect("open");
            let replay = journal.replay().expect("torn header must replay cleanly");
            assert!(replay.records.is_empty());
            assert_eq!(replay.discarded_tail_bytes, partial.len());
            assert!(replay.had_torn_tail());
            let _ = std::fs::remove_file(&path);
        }

        let bad_path = scratch_path("bad_head");
        std::fs::write(&bad_path, b"BA").expect("write bad magic");
        assert!(WalJournal::open(&bad_path).expect("open").replay().is_err());
        let _ = std::fs::remove_file(&bad_path);
    }

    #[test]
    fn checkpoint_releases_cached_handle_for_reopen_and_append() {
        let path = scratch_path("reuse_handle");
        let journal = WalJournal::open(&path).expect("open");
        journal
            .append(&WalRecord::BeginTx {
                tx_id: "tx-1".to_owned(),
                timestamp_ms: 10,
            })
            .expect("append 1");
        journal
            .append(&WalRecord::CommitTx {
                tx_id: "tx-1".to_owned(),
                commit_oid: oid_from(0x77),
            })
            .expect("append 2");
        journal
            .checkpoint()
            .expect("checkpoint must drop handle and delete");
        assert!(!path.exists());

        journal
            .append(&WalRecord::BeginTx {
                tx_id: "tx-2".to_owned(),
                timestamp_ms: 20,
            })
            .expect("append after checkpoint reopens cleanly");
        assert_eq!(journal.read_all().expect("read").len(), 1);
        let _ = std::fs::remove_file(&path);
    }
}
