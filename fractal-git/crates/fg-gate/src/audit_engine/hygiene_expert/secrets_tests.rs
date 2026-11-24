//! Module: fg-gate — Secret Scanner Unit Tests
//! File Path: crates/fg-gate/src/audit_engine/hygiene_expert/secrets_tests.rs
//! Architecture Role: Validates Aho-Corasick prefix matches, Shannon entropy detection, and FP filters.

#[cfg(test)]
mod tests {
    use super::super::secrets::scan_content_secrets;

    #[test]
    fn detects_prefixed_keys_jwt_and_high_entropy_assignments() {
        let mut src = String::new();
        src.push_str(concat!("const a = 'ghp", "_AbCdEf1234567890XyZw';\n"));
        src.push_str(concat!("const b = 'github_", "pat_11ABCDEF2233445566';\n"));
        src.push_str(concat!("const c = 'sk-", "proj-AbCdEf1234567890XyZw';\n"));
        src.push_str(concat!("const d = 'AK", "IAIOSFODNN7QWER1234';\n"));
        src.push_str(concat!(
            "const e = 'eyJhb",
            "GciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0In0.SflKxwRJ';\n"
        ));
        src.push_str("const api_secret = \"xK9mQ2pL7vR4zW8nB3cT6yH1jF5dA0sE\";\n");

        let hits = scan_content_secrets(&src);
        assert_eq!(hits.len(), 6, "expected 6 detections, got {hits:?}");
    }

    #[test]
    fn suppresses_uuid_sha_urls_placeholders_and_allow_directives() {
        let mut safe = String::new();
        safe.push_str("const request_secret = \"123e4567-e89b-12d3-a456-426614174000\";\n");
        safe.push_str("const commit_token = \"0123456789abcdef0123456789abcdef01234567\";\n");
        safe.push_str("const blob_hash_token = \"a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90\";\n");
        safe.push_str(
            "const endpoint_token = \"https://api.service.local/v1/oauth/authorize/callback\";\n",
        );
        safe.push_str("const placeholder_key = \"EXAMPLE_TOKEN_xK9mQ2pL7vR4zW8n\";\n");
        safe.push_str(concat!(
            "const suppressed = 'ghp",
            "_AbCdEf1234567890XyZw'; // taxis:allow-secret\n"
        ));

        let hits = scan_content_secrets(&safe);
        assert!(
            hits.is_empty(),
            "expected zero false positives, got {hits:?}"
        );
    }
}
