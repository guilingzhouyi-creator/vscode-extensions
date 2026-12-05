use super::{blake3_hash, Blake3Hasher};
use crate::simd::encode_hex_string_simd;

fn test_pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

#[test]
fn official_blake3_test_vectors_match_byte_for_byte() {
    let expected_vectors: &[(usize, &str)] = &[
        (
            0,
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        (
            1,
            "2d3adedff11b61f14c886e35afa036736dcd87a74d27b5c1510225d0f592e213",
        ),
        (
            3,
            "e1be4d7a8ab5560aa4199eea339849ba8e293d55ca0a81006726d184519e647f",
        ),
        (
            64,
            "4eed7141ea4a5cd4b788606bd23f46e212af9cacebacdc7d1f4c6dc7f2511b98",
        ),
        (
            65,
            "de1e5fa0be70df6d2be8fffd0e99ceaa8eb6e8c93a63f2d8d1c30ecb6b263dee",
        ),
        (
            1024,
            "42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7",
        ),
        (
            1025,
            "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444",
        ),
        (
            2048,
            "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a",
        ),
        (
            3072,
            "b98cb0ff3623be03326b373de6b9095218513e64f1ee2edd2525c7ad1e5cffd2",
        ),
        (
            4096,
            "015094013f57a5277b59d8475c0501042c0b642e531b0a1c8f58d2163229e969",
        ),
        (
            8192,
            "aae792484c8efe4f19e2ca7d371d8c467ffb10748d8a5a1ae579948f718a2a63",
        ),
        (
            16384,
            "f875d6646de28985646f34ee13be9a576fd515f76b5b0a26bb324735041ddde4",
        ),
        (
            31744,
            "62b6960e1a44bcc1eb1a611a8d6235b6b4b78f32e7abc4fb4c6cdcce94895c47",
        ),
        (
            102400,
            "bc3e3d41a1146b069abffad3c0d44860cf664390afce4d9661f7902e7943e085",
        ),
    ];

    for &(len, expected_hex) in expected_vectors {
        let data = test_pattern(len);
        let one_shot = blake3_hash(&data);
        assert_eq!(
            encode_hex_string_simd(&one_shot),
            expected_hex,
            "one-shot BLAKE3 mismatch at len={len}"
        );

        // Multi-split streaming must produce the exact same Merkle digest.
        let mut streaming = Blake3Hasher::new();
        for chunk in data.chunks(137) {
            streaming.update(chunk);
        }
        assert_eq!(
            streaming.finalize(),
            one_shot,
            "streaming BLAKE3 mismatch at len={len}"
        );
    }
}

#[test]
fn simd_and_streaming_match_across_chunk_boundaries() {
    let lens: &[usize] = if cfg!(miri) {
        &[4095, 4096, 4097, 8193]
    } else {
        &[4095, 4096, 4097, 8191, 8192, 8193, 12289, 17333]
    };
    for &len in lens {
        let data = test_pattern(len);
        let oneshot = blake3_hash(&data);
        let mut byte_by_byte = Blake3Hasher::new();
        for chunk in data.chunks(31) {
            byte_by_byte.update(chunk);
        }
        assert_eq!(
            byte_by_byte.finalize(),
            oneshot,
            "parity mismatch at len={len}"
        );
    }
}
