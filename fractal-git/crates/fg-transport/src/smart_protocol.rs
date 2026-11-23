//! Module: fg-transport — Git Smart Protocol Engine
//! File Path: crates/fg-transport/src/smart_protocol.rs
//! Architecture Role: Implements Git protocol capability advertisement and command negotiation,
//!   enabling standard Git CLI (`git clone`, `git fetch`) to interoperate with Fractal Git.
//! Dependencies & Triggers: Consumed by transport remote server handlers and protocol bridges.
//! Responsibilities: Formats protocol version 2 advertisements and ref listing lines.
//! Exit Semantics & Design Rationale: Complies with standard Git Smart Protocol v2 wire specification.
//!
//! Domain Governance Rules: FGT-TRN-001 (smart wire protocol), FGT-COR-001.

use fg_core::error::FractalResult;

use crate::packetline::PacketLine;
pub use crate::protocol_request::{SmartV2Command, SmartV2Request};

/// Git Smart Protocol v2 capability advertisement and request parser.
pub struct ProtocolV2Handler;

impl ProtocolV2Handler {
    /// Builds standard Git wire protocol v2 initial capability advertisement.
    ///
    /// # Errors
    ///
    /// Returns [`fg_core::error::FractalError::ObjectCodec`] if any capability line exceeds the
    /// packet-line maximum payload size.
    pub fn build_advertisement() -> FractalResult<Vec<u8>> {
        let mut response = Vec::new();
        response.extend_from_slice(&PacketLine::try_encode_line("version 2\n")?);
        response.extend_from_slice(&PacketLine::try_encode_line("agent=fractal-git/0.1.0\n")?);
        response.extend_from_slice(&PacketLine::try_encode_line("ls-refs\n")?);
        response.extend_from_slice(&PacketLine::try_encode_line("fetch=shallow\n")?);
        response.extend_from_slice(&PacketLine::flush());
        Ok(response)
    }

    /// Formats an `ls-refs` response line: `<40-hex-oid> <ref_name>\n`.
    ///
    /// # Errors
    ///
    /// Returns [`fg_core::error::FractalError::ObjectCodec`] if the formatted line exceeds
    /// [`crate::packetline::MAX_PKT_DATA_LEN`].
    pub fn format_ref_line(ref_name: &str, oid_hex: &str) -> FractalResult<Vec<u8>> {
        let line = format!("{} {}\n", oid_hex, ref_name);
        PacketLine::try_encode_line(&line)
    }

    /// Parses a raw client Smart Protocol v2 request stream into a structured `SmartV2Request`.
    pub fn parse_request(bytes: &[u8]) -> FractalResult<SmartV2Request> {
        SmartV2Request::parse(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packetline::MAX_PKT_DATA_LEN;

    #[test]
    fn test_protocol_v2_advertisement_and_ref_line_roundtrip() {
        let adv = ProtocolV2Handler::build_advertisement().expect("advertisement");
        let lines = PacketLine::decode(&adv).expect("decode advertisement");
        assert_eq!(
            lines,
            vec![
                "version 2",
                "agent=fractal-git/0.1.0",
                "ls-refs",
                "fetch=shallow"
            ]
        );

        let oid_hex = "0123456789abcdef0123456789abcdef01234567";
        let ref_pkt =
            ProtocolV2Handler::format_ref_line("refs/heads/main", oid_hex).expect("ref line");
        let ref_lines = PacketLine::decode(&ref_pkt).expect("decode ref line");
        assert_eq!(ref_lines, vec![format!("{oid_hex} refs/heads/main")]);
    }

    #[test]
    fn test_protocol_v2_format_ref_line_rejects_oversized_ref() {
        let oid_hex = "0123456789abcdef0123456789abcdef01234567";
        let oversized_ref = "r".repeat(MAX_PKT_DATA_LEN);
        assert!(ProtocolV2Handler::format_ref_line(&oversized_ref, oid_hex).is_err());
    }
}
