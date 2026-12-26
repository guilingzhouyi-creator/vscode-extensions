//! Module: fg-gate — Secret Scanner Unit Tests
//! File Path: crates/fg-gate/src/audit_engine/hygiene_expert/secrets_tests.rs
//! Architecture Role: Validates Aho-Corasick prefix matches, Shannon entropy detection, and FP filters.

#[cfg(test)]
mod tests {
    use super::super::secrets::{
        detect_high_entropy_assignment, detect_line_secret, scan_content_secrets,
        scan_content_secrets_unfiltered,
    };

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

    #[test]
    fn teddy_prefilter_matches_unfiltered_across_100kib_prefixes_case_keywords_and_boundaries() {
        let mut clean = String::with_capacity(110 * 1024);
        for idx in 0..2_000usize {
            use std::fmt::Write;
            let _ = writeln!(
                clean,
                "let value_{idx} = compute_metric({idx}, \"ordinary_non_secret_label_{idx}\");"
            );
        }
        assert!(clean.len() > 100 * 1024);
        assert_eq!(
            scan_content_secrets(&clean),
            scan_content_secrets_unfiltered(&clean)
        );
        assert!(scan_content_secrets(&clean).is_empty());

        let mut corpus = String::new();
        let prefixed_tokens = [
            concat!("ghp", "_AbCdEf1234567890XyZw"),
            concat!("gho", "_AbCdEf1234567890XyZw"),
            concat!("ghu", "_AbCdEf1234567890XyZw"),
            concat!("ghs", "_AbCdEf1234567890XyZw"),
            concat!("github_", "pat_11ABCDEF2233445566"),
            concat!("sk_", "live_AbCdEf1234567890XyZw"),
            concat!("rk_", "live_AbCdEf1234567890XyZw"),
            concat!("sk-", "proj-AbCdEf1234567890XyZw"),
            concat!("sk-", "ant-AbCdEf1234567890XyZw"),
            concat!("xox", "b-1234567890AbCdEfGh"),
            concat!("xox", "p-1234567890AbCdEfGh"),
            concat!("AI", "zaSyAbCdEf1234567890XyZw"),
            concat!("AK", "IAIOSFODNN7QWER1234"),
            concat!("AS", "IAIOSFODNN7QWER1234"),
            concat!(
                "eyJhb",
                "GciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0In0.SflKxwRJ"
            ),
        ];
        for (idx, token) in prefixed_tokens.iter().enumerate() {
            let pad = "x".repeat(idx % 35);
            corpus.push_str(&format!("let v_{pad} = \"{token}\";\n"));
        }
        corpus.push_str(concat!(
            "let pem = \"-----BEG",
            "IN RSA PRIVATE KE",
            "Y-----\";\r\n"
        ));

        let context_lines = [
            "const APP_SECRET = \"xK9mQ2pL7vR4zW8nB3cT6yH1jF5dA0sE\";\n",
            "const Service_Token: &str = \"mN4qR9wX2bV7kL1pZ6cF3tH8jD5sA0yE\";\r\n",
            "let API_KEY = \"qW7eR4tY9uI2oP5aS8dF1gH6jK3lZ0xC\";\n",
            "let Password = \"zX5cV8bN2mK9jH4gF7dS1aP6oI3uY0tR\";\n",
            "let PRIVATE_KEY = \"pL8oK3iJ6uH9yG2tF5rD4eS1wA7qZ0xC\";\n",
            "let Access_Key = \"nB4vC7xZ1mK9lJ6hG3fD8sA2pO5iU0yT\";\n",
            "let auth_token = \"vC6xZ9aS3dF7gH1jK5lP2oI8uY4tR0eW\";\n",
        ];
        for line in context_lines {
            corpus.push_str(line);
        }
        // Boundary padding across 16B / 32B SIMD lane edges and final line without trailing newline.
        for pad_len in [0usize, 1, 14, 15, 16, 17, 30, 31, 32, 33] {
            let pad = "a".repeat(pad_len);
            corpus.push_str(&format!(
                "let k_{pad} = \"{}\";\n",
                concat!("ghp", "_1234567890AbCdEfGhIj")
            ));
        }
        corpus.push_str(concat!("let tail = \"ghp", "_FinalBoundaryToken1234\""));

        let actual = scan_content_secrets(&corpus);
        let expected = scan_content_secrets_unfiltered(&corpus);
        assert_eq!(actual, expected);
        assert_eq!(
            actual.len(),
            prefixed_tokens.len() + 1 + context_lines.len() + 11
        );

        // Verify direct line-level detection matches on boundary lines too.
        assert!(detect_line_secret(concat!("x = 'AK", "IAIOSFODNN7QWER1234'")).is_some());
        assert!(detect_line_secret("SECRET = \"xK9mQ2pL7vR4zW8nB3cT6yH1jF5dA0sE\"").is_some());
    }

    #[test]
    fn teddy_prefixes_cover_all_ac_markers_with_zero_nibble_cross_products() {
        use std::collections::BTreeSet;

        use super::super::secrets::secret_teddy;
        use super::super::secrets_rules::AC_MARKERS;

        let prefilter = secret_teddy().expect("secret teddy prefilter builds");
        let expected_pairs: BTreeSet<[u8; 2]> = AC_MARKERS
            .iter()
            .map(|marker| {
                let bytes = marker.as_bytes();
                [bytes[0], bytes[1]]
            })
            .collect();
        assert_eq!(expected_pairs.len(), 10);

        for marker in AC_MARKERS {
            assert!(
                prefilter.find_candidate(marker.as_bytes(), 0).is_some(),
                "marker {marker:?} missed by Teddy prefilter"
            );
        }

        let mut matched_pairs = BTreeSet::new();
        for b0 in 0u8..=u8::MAX {
            for b1 in 0u8..=u8::MAX {
                let pair = [b0, b1];
                if prefilter.find_candidate(&pair, 0).is_some() {
                    matched_pairs.insert(pair);
                }
            }
        }
        assert_eq!(
            matched_pairs, expected_pairs,
            "Teddy prefilter must have zero nibble cross-product false positives"
        );
    }

    #[test]
    fn deferred_allow_directives_and_rhs_fast_reject_match_unfiltered() {
        let mut corpus = String::new();
        corpus.push_str("let secret = compute_without_quotes(12345);\n");
        corpus.push_str("let password = \"short\";\n");
        corpus.push_str(concat!(
            "let token = 'ghp",
            "_AbCdEf1234567890XyZw'; // gitleaks:allow\n"
        ));
        corpus.push_str(
            "let api_secret = \"xK9mQ2pL7vR4zW8nB3cT6yH1jF5dA0sE\"; // taxis:allow-secret\n",
        );
        corpus.push_str("let api_secret = \"xK9mQ2pL7vR4zW8nB3cT6yH1jF5dA0sE\";\n");

        let actual = scan_content_secrets(&corpus);
        let expected = scan_content_secrets_unfiltered(&corpus);
        assert_eq!(actual, expected);
        assert_eq!(actual.len(), 1);
        assert_eq!(actual[0].0, 5);
    }

    #[test]
    fn high_entropy_assignment_fast_path_preserves_detection_and_skips_plain_lines() {
        assert!(detect_high_entropy_assignment("let value = plain_identifier;").is_none());
        assert!(detect_high_entropy_assignment("secret = \"short\"").is_none());
        assert!(detect_high_entropy_assignment(concat!(
            "api_key = \"Zx9Qv7Lm2Np4",
            "Kr8Wt3Yb6Hc5Jd\""
        ))
        .is_some());
        assert!(detect_high_entropy_assignment(concat!(
            "\"auth_token\": 'Qm8Rz3Wp5Kv2",
            "Nx7Yc9Bt4Hf6Lg'"
        ))
        .is_some());
    }
}
