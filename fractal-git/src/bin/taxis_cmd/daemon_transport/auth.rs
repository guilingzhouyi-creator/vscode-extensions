//! Module: taxis_cmd::daemon_transport — Session Token Generator
//! File Path: src/bin/taxis_cmd/daemon_transport/auth.rs
//! Architecture Role: Generates per-session loopback tokens from the OS CSPRNG for daemon `HelloAuth`.
//! Dependencies & Triggers: Used by `listener.rs` during persistent daemon startup.
//! Responsibilities: Produce 64-hex-character session tokens without predictable fallback entropy.
//! Exit Semantics & Design Rationale: Fails closed when OS entropy is unavailable.

use fg_core::error::{FractalError, FractalResult};

pub(super) fn generate_session_token_hex() -> FractalResult<String> {
    let mut entropy = [0u8; 32];
    fg_native::fill_random_bytes(&mut entropy).map_err(|random_err| {
        FractalError::ObjectCodec(format!(
            "OS CSPRNG unavailable for daemon session token: {random_err}"
        ))
    })?;
    let mut out = String::with_capacity(64);
    for byte in entropy {
        out.push(hex_nibble(byte >> 4));
        out.push(hex_nibble(byte & 0x0f));
    }
    Ok(out)
}

const fn hex_nibble(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'a' + (nibble - 10)) as char,
        _ => '0',
    }
}
