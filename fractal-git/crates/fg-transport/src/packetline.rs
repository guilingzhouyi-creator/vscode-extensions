//! Module: fg-transport — Git Pkt-Line Wire Protocol Codec
//! File Path: crates/fg-transport/src/packetline.rs
//! Architecture Role: Encodes and decodes canonical Git packet-line binary stream frames,
//!   supporting flush (0000), delimiter (0001), and standard length-prefixed text/binary lines.
//! Dependencies & Triggers: Consumed by Git Smart Protocol handlers and transport remotes.
//! Responsibilities: Format and parse 4-hex-digit length prefixes, flush packets, and payload boundaries.
//! Exit Semantics & Design Rationale: Complies with Git wire protocol v1 and v2 specifications bit-for-bit.
//!
//! Domain Governance Rules: FGT-TRN-001 (pkt-line framing), FGT-COR-001, FGT-PRF-001.

use fg_core::error::{FractalError, FractalResult};

/// Canonical Git wire protocol flush packet (`0000`).
pub const PKT_FLUSH: &[u8] = b"0000";

/// Canonical Git wire protocol delimiter packet (`0001`).
pub const PKT_DELIM: &[u8] = b"0001";

/// Maximum pkt-line payload length (`LARGE_PACKET_DATA_MAX` = 65520 - 4 header bytes).
pub const MAX_PKT_DATA_LEN: usize = 65_516;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

#[inline]
fn encode_pkt_header(total_len: usize) -> [u8; 4] {
    [
        HEX_LOWER[(total_len >> 12) & 0x0f],
        HEX_LOWER[(total_len >> 8) & 0x0f],
        HEX_LOWER[(total_len >> 4) & 0x0f],
        HEX_LOWER[total_len & 0x0f],
    ]
}

fn encode_frame_bytes(payload: &[u8]) -> Vec<u8> {
    let total_len = payload.len() + 4;
    let mut frame = Vec::with_capacity(total_len);
    frame.extend_from_slice(&encode_pkt_header(total_len));
    frame.extend_from_slice(payload);
    frame
}

fn encode_sideband_bytes(channel: u8, payload: &[u8]) -> Vec<u8> {
    let total_len = payload.len() + 5;
    let mut frame = Vec::with_capacity(total_len);
    frame.extend_from_slice(&encode_pkt_header(total_len));
    frame.push(channel);
    frame.extend_from_slice(payload);
    frame
}

/// Packet-line encoder and decoder for standard Git wire protocol.
pub struct PacketLine;

impl PacketLine {
    /// Encodes a text line into a 4-hex-prefixed pkt-line byte buffer, rejecting payloads > [`MAX_PKT_DATA_LEN`].
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when `payload.len() > 65516`.
    pub fn try_encode_line(payload: &str) -> FractalResult<Vec<u8>> {
        if payload.len() > MAX_PKT_DATA_LEN {
            return Err(FractalError::ObjectCodec(format!(
                "pkt-line payload length {} exceeds maximum {MAX_PKT_DATA_LEN}",
                payload.len()
            )));
        }
        Ok(encode_frame_bytes(payload.as_bytes()))
    }

    /// Encodes a text line into a 4-hex-prefixed pkt-line byte buffer.
    pub fn encode_line(payload: &str) -> Vec<u8> {
        let bounded = if payload.len() > MAX_PKT_DATA_LEN {
            let mut end = MAX_PKT_DATA_LEN;
            while !payload.is_char_boundary(end) {
                end -= 1;
            }
            &payload[..end]
        } else {
            payload
        };
        encode_frame_bytes(bounded.as_bytes())
    }

    /// Encodes a binary flush packet (`0000`).
    pub fn flush() -> Vec<u8> {
        PKT_FLUSH.to_vec()
    }

    /// Encodes a binary delimiter packet (`0001`).
    pub fn delim() -> Vec<u8> {
        PKT_DELIM.to_vec()
    }

    /// Encodes a raw binary payload into a pkt-line frame, rejecting payloads > [`MAX_PKT_DATA_LEN`].
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when `payload.len() > 65516`.
    pub fn try_encode_binary(payload: &[u8]) -> FractalResult<Vec<u8>> {
        if payload.len() > MAX_PKT_DATA_LEN {
            return Err(FractalError::ObjectCodec(format!(
                "pkt-line binary payload length {} exceeds maximum {MAX_PKT_DATA_LEN}",
                payload.len()
            )));
        }
        Ok(encode_frame_bytes(payload))
    }

    /// Encodes a raw binary payload into a pkt-line frame.
    pub fn encode_binary(payload: &[u8]) -> Vec<u8> {
        let bounded = &payload[..payload.len().min(MAX_PKT_DATA_LEN)];
        encode_frame_bytes(bounded)
    }

    /// Encodes a sideband binary payload, rejecting payloads whose frame exceeds 65520 bytes.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when `payload.len() + 1 > 65516`.
    pub fn try_encode_sideband(channel: u8, payload: &[u8]) -> FractalResult<Vec<u8>> {
        if payload.len() > MAX_PKT_DATA_LEN - 1 {
            return Err(FractalError::ObjectCodec(format!(
                "pkt-line sideband payload length {} exceeds maximum {}",
                payload.len(),
                MAX_PKT_DATA_LEN - 1
            )));
        }
        Ok(encode_sideband_bytes(channel, payload))
    }

    /// Encodes a sideband binary payload (channel 1=data, 2=progress, 3=error).
    pub fn encode_sideband(channel: u8, payload: &[u8]) -> Vec<u8> {
        let bounded = &payload[..payload.len().min(MAX_PKT_DATA_LEN - 1)];
        encode_sideband_bytes(channel, bounded)
    }

    fn parse_frame_length(bytes: &[u8]) -> FractalResult<usize> {
        if bytes.len() < 4 {
            return Err(FractalError::ObjectCodec(format!(
                "Truncated pkt-line header: expected 4 bytes, only {} available",
                bytes.len()
            )));
        }

        let len_str = std::str::from_utf8(&bytes[..4]).map_err(|codec_err| {
            FractalError::ObjectCodec(format!("Invalid pkt-line hex prefix: {codec_err}"))
        })?;

        let len = usize::from_str_radix(len_str, 16).map_err(|codec_err| {
            FractalError::ObjectCodec(format!(
                "Malformed pkt-line length '{len_str}': {codec_err}"
            ))
        })?;

        if len > 2 {
            crate::validate_packetline_bounds(len)?;
            if bytes.len() < len {
                return Err(FractalError::ObjectCodec(format!(
                    "Truncated pkt-line: expected {len} bytes, only {} available",
                    bytes.len()
                )));
            }
        }

        Ok(len)
    }

    /// Decodes a raw byte buffer containing one or more packet-lines into binary slices.
    pub fn decode_binary(mut bytes: &[u8]) -> FractalResult<Vec<Vec<u8>>> {
        let mut frames = Vec::new();

        while !bytes.is_empty() {
            let len = Self::parse_frame_length(bytes)?;
            if len <= 2 {
                bytes = &bytes[4..];
                continue;
            }

            push_binary_frame(&mut frames, &bytes[4..len]);
            bytes = &bytes[len..];
        }

        Ok(frames)
    }

    /// Decodes a raw byte buffer containing one or more packet-lines.
    pub fn decode(mut bytes: &[u8]) -> FractalResult<Vec<String>> {
        let mut lines = Vec::new();

        while !bytes.is_empty() {
            let len = Self::parse_frame_length(bytes)?;
            // Control packets (0000/0001/0002) carry no payload and must be consumed before
            // payload slicing.
            if len <= 2 {
                bytes = &bytes[4..];
                continue;
            }

            let payload = std::str::from_utf8(&bytes[4..len])
                .map_err(|codec_err| {
                    FractalError::ObjectCodec(format!("Pkt-line non-UTF8 body: {codec_err}"))
                })?
                .trim_end_matches('\n');

            push_text_frame(&mut lines, payload);
            bytes = &bytes[len..];
        }

        Ok(lines)
    }
}

fn push_binary_frame(frames: &mut Vec<Vec<u8>>, slice: &[u8]) {
    frames.push(slice.to_vec());
}

fn push_text_frame(lines: &mut Vec<String>, payload: &str) {
    lines.push(payload.to_owned());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_packetline_encode_decode_roundtrip() {
        let text = "command=ls-refs";
        let encoded = PacketLine::encode_line(text);
        assert_eq!(&encoded[..4], b"0013"); // 15 + 4 = 19 (0x0013)
        let decoded = PacketLine::decode(&encoded).expect("decode text");
        assert_eq!(decoded, vec![text]);
    }

    #[test]
    fn test_packetline_binary_and_sideband() {
        let binary_payload = vec![0x00, 0xff, 0xfe, 0x12, 0x34];
        let frame = PacketLine::encode_binary(&binary_payload);
        let decoded = PacketLine::decode_binary(&frame).expect("decode binary");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0], binary_payload);

        let sideband = PacketLine::encode_sideband(1, &binary_payload);
        let decoded_sideband = PacketLine::decode_binary(&sideband).expect("decode sideband");
        assert_eq!(decoded_sideband[0][0], 1);
        assert_eq!(&decoded_sideband[0][1..], &binary_payload[..]);
    }

    #[test]
    fn test_packetline_control_and_error_handling() {
        let mut stream = Vec::new();
        stream.extend_from_slice(PKT_FLUSH);
        stream.extend_from_slice(PKT_DELIM);
        stream.extend_from_slice(&PacketLine::encode_line("hello\n"));
        let lines = PacketLine::decode(&stream).expect("decode with control");
        assert_eq!(lines, vec!["hello"]);

        // Reserved 0003
        assert!(PacketLine::decode(b"0003").is_err());
        assert!(PacketLine::decode_binary(b"0003").is_err());

        // Truncated length
        assert!(PacketLine::decode(b"000a12").is_err());

        // Trailing 1..3 truncated header bytes
        for trailing in [&b"0"[..], b"00", b"000", b"0000x", b"0004xy", b"0001abc"] {
            assert!(
                PacketLine::decode(trailing).is_err(),
                "decode should reject trailing header {trailing:?}"
            );
            assert!(
                PacketLine::decode_binary(trailing).is_err(),
                "decode_binary should reject trailing header {trailing:?}"
            );
        }

        // Lengths 65521..=65535 (fff1..=ffff) must be rejected even with full payloads
        let mut oversized_wire = b"fff1".to_vec();
        oversized_wire.resize(65_521, b'a');
        assert!(PacketLine::decode(&oversized_wire).is_err());
        assert!(PacketLine::decode_binary(&oversized_wire).is_err());

        let mut max_hex_wire = b"ffff".to_vec();
        max_hex_wire.resize(65_535, b'b');
        assert!(PacketLine::decode(&max_hex_wire).is_err());
        assert!(PacketLine::decode_binary(&max_hex_wire).is_err());

        // Maximum valid 65520 frame (fff0) succeeds
        let mut max_valid_wire = b"fff0".to_vec();
        max_valid_wire.resize(65_520, b'c');
        let decoded = PacketLine::decode(&max_valid_wire).expect("valid max pkt-line");
        assert_eq!(decoded[0].len(), MAX_PKT_DATA_LEN);
        let decoded_bin =
            PacketLine::decode_binary(&max_valid_wire).expect("valid max binary pkt-line");
        assert_eq!(decoded_bin[0].len(), MAX_PKT_DATA_LEN);
    }

    #[test]
    fn test_packetline_rejects_oversized_payload() {
        let oversized_text = "a".repeat(MAX_PKT_DATA_LEN + 1);
        assert!(PacketLine::try_encode_line(&oversized_text).is_err());

        let oversized_bin = vec![0x5au8; MAX_PKT_DATA_LEN + 1];
        assert!(PacketLine::try_encode_binary(&oversized_bin).is_err());
        assert!(PacketLine::try_encode_sideband(1, &oversized_bin).is_err());

        // Infallible methods clamp rather than emitting 5-digit hex corruption.
        let clamped = PacketLine::encode_binary(&oversized_bin);
        assert_eq!(&clamped[..4], b"fff0");
        assert_eq!(clamped.len(), 65_520);
    }
}
