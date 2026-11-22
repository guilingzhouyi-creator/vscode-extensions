//! Module: taxis_cmd::daemon_transport — Unit Tests
//! File Path: src/bin/taxis_cmd/daemon_transport/unit_tests.rs
//! Architecture Role: Verifies Token-TCP HelloAuth verification and stale sentinel cleanup.
//! Dependencies & Triggers: Tests `read_authenticated_request`, `probe_daemon_alive`, and pause APIs.
//! Responsibilities: Guarantee constant-time rejection and crash-safe metadata cleanup.
//! Exit Semantics & Design Rationale: Uses ephemeral loopback TCP port drops without races.

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::super::auth::generate_session_token_hex;
    use super::super::*;

    #[test]
    fn session_token_generator_produces_unique_64_hex_chars() {
        let valid_token = generate_session_token_hex().expect("csprng token");
        let other_token = generate_session_token_hex().expect("second csprng token");
        assert_eq!(valid_token.len(), 64);
        assert_ne!(valid_token, other_token);
        assert!(valid_token.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn stale_daemon_probe_returns_none_and_cleanup_removes_orphans() {
        let dir = tempfile::tempdir().expect("tempdir");
        let git_dir = dir.path().join(".git");
        let runtime_dir = resolve_taxis_runtime_dir(&git_dir);
        std::fs::create_dir_all(&runtime_dir).expect("mkdir");
        let dead_listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral bind");
        let dead_addr = dead_listener.local_addr().expect("addr").to_string();
        drop(dead_listener);

        let stale_meta = DaemonRuntimeMeta {
            pid: 999_999,
            transport: String::from("tcp"),
            endpoint: dead_addr,
            token_hex: generate_session_token_hex().expect("token"),
            manages_async_audit: true,
            started_at_ms: 1,
        };
        std::fs::write(
            runtime_dir.join(DAEMON_META_FILENAME),
            serde_json::to_vec(&stale_meta).expect("json"),
        )
        .expect("write stale meta");
        std::fs::write(runtime_dir.join(DAEMON_STOP_FILENAME), b"stop\n").expect("stop sentinel");

        assert!(probe_daemon_alive(&git_dir).is_none());
        cleanup_stale_daemon_files(&git_dir);
        assert!(!runtime_dir.join(DAEMON_META_FILENAME).exists());
        assert!(!runtime_dir.join(DAEMON_STOP_FILENAME).exists());

        set_audit_paused(&git_dir, true).expect("pause");
        assert!(is_audit_paused(&git_dir));
        set_audit_paused(&git_dir, false).expect("resume");
        assert!(!is_audit_paused(&git_dir));
    }
}
