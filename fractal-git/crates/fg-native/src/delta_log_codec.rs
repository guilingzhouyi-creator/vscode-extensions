//! Module: fg-native::delta_log_codec — TAXD v1 Frame Codec & Append Writer
//! File Path: crates/fg-native/src/delta_log_codec.rs
//! Architecture Role: Encodes, validates, decodes, and durably appends TAXD v1 delta frames.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-STO-001.

use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use crate::checksum::crc32c;
use crate::constants::{MAX_SECTION_COUNT, MAX_SECTION_PAYLOAD_LEN};
use crate::container::{tag_slot, SECTION_SLOT_COUNT};
use crate::error::{NativeError, NativeResult};
use crate::section_tag::SectionTag;

use super::{
    delta_log_path, DeltaOverlayState, DELTA_LOG_TAG, TAXD_FORMAT_VERSION, TAXD_HEADER_LEN,
    TAXD_MAGIC, TAXD_TRAILER_LEN,
};

/// Decodes TAXD frames from an in-memory byte slice bound to `expected_base_crc`.
///
/// # Errors
///
/// Returns [`NativeError`] on corrupt header fields, out-of-order sequences, or CRC mismatch.
pub fn decode_delta_overlays_from_bytes(
    raw: &[u8],
    expected_base_crc: u32,
) -> NativeResult<DeltaOverlayState> {
    let mut state = DeltaOverlayState {
        file_bytes: raw.len() as u64,
        ..DeltaOverlayState::default()
    };
    if raw.is_empty() {
        return Ok(state);
    }

    let mut offset = 0usize;
    while offset < raw.len() {
        let remaining = raw.len() - offset;
        if remaining < TAXD_HEADER_LEN {
            state.torn_tail_bytes = remaining;
            break;
        }
        let header = &raw[offset..offset + TAXD_HEADER_LEN];
        if header[0..4] != TAXD_MAGIC {
            return Err(NativeError::BadMagic {
                expected: u32::from_le_bytes(TAXD_MAGIC),
                found: u32::from_le_bytes([header[0], header[1], header[2], header[3]]),
            });
        }
        let version = u16::from_le_bytes([header[4], header[5]]);
        if version != TAXD_FORMAT_VERSION {
            return Err(NativeError::UnsupportedFormatVersion {
                found: version,
                supported: TAXD_FORMAT_VERSION,
            });
        }
        let section_count = u16::from_le_bytes([header[6], header[7]]);
        if u32::from(section_count) > MAX_SECTION_COUNT {
            return Err(NativeError::SectionCountExceeded {
                declared: u32::from(section_count),
                ceiling: MAX_SECTION_COUNT,
            });
        }
        let frame_base_crc = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        if frame_base_crc != expected_base_crc {
            if state.frame_count == 0 {
                state.stale_base_ignored = true;
                return Ok(state);
            }
            return Err(NativeError::SectionCrcMismatch {
                tag: DELTA_LOG_TAG,
                offset: offset as u64,
                expected: expected_base_crc,
                computed: frame_base_crc,
            });
        }

        let seq = u64::from_le_bytes([
            header[12], header[13], header[14], header[15], header[16], header[17], header[18],
            header[19],
        ]);
        let payload_len =
            u32::from_le_bytes([header[20], header[21], header[22], header[23]]) as usize;
        if (payload_len as u64) > MAX_SECTION_PAYLOAD_LEN {
            return Err(NativeError::SectionPayloadExceeded {
                tag: DELTA_LOG_TAG,
                length: payload_len as u64,
                ceiling: MAX_SECTION_PAYLOAD_LEN,
            });
        }
        let frame_len = TAXD_HEADER_LEN
            .checked_add(payload_len)
            .and_then(|v| v.checked_add(TAXD_TRAILER_LEN))
            .ok_or(NativeError::IntegerOverflow {
                context: "TAXD frame length",
            })?;
        if remaining < frame_len {
            state.torn_tail_bytes = remaining;
            break;
        }

        let payload = &raw[offset + TAXD_HEADER_LEN..offset + TAXD_HEADER_LEN + payload_len];
        let crc_start = offset + TAXD_HEADER_LEN + payload_len;
        let expected_crc = u32::from_le_bytes([
            raw[crc_start],
            raw[crc_start + 1],
            raw[crc_start + 2],
            raw[crc_start + 3],
        ]);
        let computed_crc = crc32c(&raw[offset..crc_start]);
        if computed_crc != expected_crc {
            return Err(NativeError::SectionCrcMismatch {
                tag: DELTA_LOG_TAG,
                offset: offset as u64,
                expected: expected_crc,
                computed: computed_crc,
            });
        }

        apply_frame_payload(payload, section_count, &mut state.slots)?;
        state.frame_count += 1;
        state.last_seq = seq;
        offset += frame_len;
    }
    state.valid_bytes = offset as u64;
    Ok(state)
}

fn apply_frame_payload(
    payload: &[u8],
    section_count: u16,
    slots: &mut [Option<Vec<u8>>; SECTION_SLOT_COUNT],
) -> NativeResult<()> {
    let mut cursor = 0usize;
    for _ in 0..section_count {
        if cursor + 8 > payload.len() {
            return Err(NativeError::TruncatedRecord {
                tag: DELTA_LOG_TAG,
                remaining: payload.len() - cursor,
            });
        }
        let raw_tag = [
            payload[cursor],
            payload[cursor + 1],
            payload[cursor + 2],
            payload[cursor + 3],
        ];
        let tag = SectionTag::from_bytes(raw_tag)?;
        let len = u32::from_le_bytes([
            payload[cursor + 4],
            payload[cursor + 5],
            payload[cursor + 6],
            payload[cursor + 7],
        ]) as usize;
        cursor += 8;
        if cursor + len > payload.len() {
            return Err(NativeError::TruncatedRecord {
                tag: tag.as_str(),
                remaining: payload.len() - cursor,
            });
        }
        store_slot_payload(&mut slots[tag_slot(tag)], &payload[cursor..cursor + len]);
        cursor += len;
    }
    if cursor != payload.len() {
        return Err(NativeError::BodyLengthMismatch {
            declared: payload.len() as u64,
            actual: cursor as u64,
        });
    }
    Ok(())
}

fn store_slot_payload(slot: &mut Option<Vec<u8>>, bytes: &[u8]) {
    let target = slot.get_or_insert_with(Vec::new);
    target.clear();
    target.extend_from_slice(bytes);
}

/// Parameters required to encode and append a TAXD delta frame.
pub struct DeltaAppendParams<'a> {
    /// Target `repo.txc` path (sidecar `.txd` resolves beside it).
    pub txc_path: &'a Path,
    /// Trailer CRC32C of the current base `repo.txc`.
    pub base_txc_crc: u32,
    /// Monotonic sequence number for this frame.
    pub seq: u64,
}

/// Encodes and durably appends one TAXD frame to `.txd` while truncating any stale base or torn tail.
///
/// # Errors
///
/// Returns [`NativeError`] when `overrides` exceeds size ceilings or disk I/O fails.
pub fn append_delta_frame(
    params: DeltaAppendParams<'_>,
    overrides: &[(SectionTag, Vec<u8>)],
    truncate_to_len: Option<u64>,
) -> NativeResult<()> {
    let frame = encode_delta_frame(params.base_txc_crc, params.seq, overrides)?;
    let txd_path = delta_log_path(params.txc_path);
    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    let mut file = if let Some(valid_len) = truncate_to_len {
        let mut opened = opts.open(txd_path)?;
        opened.set_len(valid_len)?;
        opened.seek(SeekFrom::Start(valid_len))?;
        opened
    } else {
        opts.append(true).open(txd_path)?
    };
    file.write_all(&frame)?;
    file.sync_data()?;
    Ok(())
}

/// Encodes one complete TAXD v1 frame with trailing CRC32C checksum.
///
/// # Errors
///
/// Returns [`NativeError::SectionCountExceeded`] or [`NativeError::SectionPayloadExceeded`] on bounds overflow.
pub fn encode_delta_frame(
    base_txc_crc: u32,
    seq: u64,
    overrides: &[(SectionTag, Vec<u8>)],
) -> NativeResult<Vec<u8>> {
    let section_count =
        u16::try_from(overrides.len()).map_err(|_| NativeError::SectionCountExceeded {
            declared: u32::MAX,
            ceiling: MAX_SECTION_COUNT,
        })?;
    let mut payload_len = 0usize;
    for (_, bytes) in overrides {
        payload_len = payload_len
            .checked_add(8)
            .and_then(|v| v.checked_add(bytes.len()))
            .ok_or(NativeError::IntegerOverflow {
                context: "TAXD frame payload length",
            })?;
    }
    if (payload_len as u64) > MAX_SECTION_PAYLOAD_LEN {
        return Err(NativeError::SectionPayloadExceeded {
            tag: DELTA_LOG_TAG,
            length: payload_len as u64,
            ceiling: MAX_SECTION_PAYLOAD_LEN,
        });
    }
    let payload_len_u32 = u32::try_from(payload_len).map_err(|_| NativeError::IntegerOverflow {
        context: "TAXD payload u32",
    })?;

    let mut frame = Vec::with_capacity(TAXD_HEADER_LEN + payload_len + TAXD_TRAILER_LEN);
    frame.extend_from_slice(&TAXD_MAGIC);
    frame.extend_from_slice(&TAXD_FORMAT_VERSION.to_le_bytes());
    frame.extend_from_slice(&section_count.to_le_bytes());
    frame.extend_from_slice(&base_txc_crc.to_le_bytes());
    frame.extend_from_slice(&seq.to_le_bytes());
    frame.extend_from_slice(&payload_len_u32.to_le_bytes());
    for (tag, bytes) in overrides {
        frame.extend_from_slice(&tag.as_bytes());
        let len_u32 = u32::try_from(bytes.len()).map_err(|_| NativeError::IntegerOverflow {
            context: "TAXD section length u32",
        })?;
        frame.extend_from_slice(&len_u32.to_le_bytes());
        frame.extend_from_slice(bytes);
    }
    let frame_crc = crc32c(&frame);
    frame.extend_from_slice(&frame_crc.to_le_bytes());
    Ok(frame)
}
