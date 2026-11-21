//! Module: taxis_cmd::daemon_transport — Token Auth & Authenticated IPC Frame Reader
//! File Path: src/bin/taxis_cmd/daemon_transport/auth.rs
//! Architecture Role: Generates per-session loopback tokens and validates `HelloAuth` handshakes
//!   in constant time before dispatching length-prefixed IPC frames.
//! Dependencies & Triggers: Used by `listener.rs`, `daemon_ipc_dispatch`, and transport tests.
//! Responsibilities: Reject unauthenticated or tampered IPC frames and oversized (>16 MiB) payloads.
//! Exit Semantics & Design Rationale: Constant-time equality blocks timing side channels.

use std::io::Read;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::authority::ct_eq_bytes;
use fractal_git::server::MAX_IPC_FRAME_PAYLOAD_BYTES;
use fractal_git::{IpcCodec, IpcMessage};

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

/// Reads length-prefixed IPC frames from a connected stream (expecting `HelloAuth` first).
///
/// # Errors
///
/// Propagates socket read errors or malformed IPC framing errors.
pub fn read_authenticated_request<S: Read>(
    stream: &mut S,
    expected_token_hex: &str,
    require_hello_auth: bool,
) -> FractalResult<Option<IpcMessage>> {
    let mut buffer = Vec::with_capacity(512);
    let mut auth_verified = !require_hello_auth;

    loop {
        let Some(frame) = IpcCodec::read_bounded_frame(stream, &mut buffer)? else {
            return Ok(None);
        };
        if let Some(accepted) =
            process_decoded_auth_frame(frame, expected_token_hex, &mut auth_verified)?
        {
            return Ok(Some(accepted));
        }
    }
}

fn process_decoded_auth_frame(
    frame: IpcMessage,
    expected_token_hex: &str,
    auth_verified: &mut bool,
) -> FractalResult<Option<IpcMessage>> {
    match frame {
        IpcMessage::HelloAuth { token } => {
            if !ct_eq_bytes(token.as_bytes(), expected_token_hex.as_bytes()) {
                return Err(err_invalid_daemon_token());
            }
            *auth_verified = true;
            Ok(None)
        }
        other => {
            if !*auth_verified {
                return Err(err_unauthenticated_ipc());
            }
            Ok(Some(other))
        }
    }
}

#[allow(dead_code)]
fn err_ipc_frame_limit() -> FractalError {
    FractalError::ObjectCodec(format!(
        "IPC request exceeded {MAX_IPC_FRAME_PAYLOAD_BYTES} byte frame limit"
    ))
}

fn err_invalid_daemon_token() -> FractalError {
    FractalError::AccessDenied(String::from("invalid loopback daemon authentication token"))
}

fn err_unauthenticated_ipc() -> FractalError {
    FractalError::AccessDenied(String::from(
        "unauthenticated IPC command rejected prior to HelloAuth",
    ))
}
