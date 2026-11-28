//! Module: Native Acceleration Kernel — MinHash, LSH & Clone Detection
//! Crate: ops-clone
//! Architecture Role: Rolling polynomial hash and LSH MinHash indexing for
//! sub-quadratic code clone detection and cross-file duplicate identification.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default)]
struct FxHasher64(u64);

impl FxHasher64 {
    const SEED: u64 = 0x517cc1b727220a95;

    #[inline(always)]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(Self::SEED);
    }
}

impl Hasher for FxHasher64 {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let word = u64::from_ne_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]);
            self.mix(word);
            bytes = &bytes[8..];
        }
        let mut tail = 0u64;
        for (idx, &b) in bytes.iter().enumerate() {
            tail |= u64::from(b) << (idx * 8);
        }
        if !bytes.is_empty() {
            self.mix(tail);
        }
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.mix(i as u64);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }
}

type FxHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher64>>;

const FNV1A_32_PRIME: u32 = 0x01000193;
const FNV1A_32_OFFSET_BASIS: u32 = 0x811c9dc5;

pub const MINHASH_PERMUTATIONS: usize = 64;

/// 64 fixed deterministic (a, b) universal hash coefficients (a odd, coprime to 2^32)
pub const HASH_COEFFS: [(u32, u32); 64] = [
    (1103515245, 12345),
    (1664525, 1013904223),
    (22695477, 1),
    (69069, 5),
    (134775813, 1),
    (214013, 2531011),
    (16807, 0),
    (48271, 0),
    (65539, 0),
    (314159269, 271828183),
    (271828183, 314159269),
    (1234567891, 987654321),
    (987654321, 1234567891),
    (362436069, 521288629),
    (521288629, 362436069),
    (1588635695, 1111111111),
    (1111111111, 1588635695),
    (17711, 28657),
    (28657, 17711),
    (46368, 75025),
    (75025, 46368),
    (121393, 196418),
    (196418, 121393),
    (317811, 514229),
    (514229, 317811),
    (832040, 1346269),
    (1346269, 832040),
    (2178309, 3524578),
    (3524578, 2178309),
    (5702887, 9227465),
    (9227465, 5702887),
    (14930352, 24157817),
    (24157817, 14930352),
    (39088169, 63245986),
    (63245986, 39088169),
    (102334155, 165580141),
    (165580141, 102334155),
    (267914296, 433494437),
    (433494437, 267914296),
    (701408733, 1134903170),
    (1134903170, 701408733),
    (1836311903, 1969814873),
    (1969814873, 1836311903),
    (2042071191, 1374719261),
    (1374719261, 2042071191),
    (3416790453, 2748779069),
    (2748779069, 3416790453),
    (1867169421, 3928172901),
    (3928172901, 1867169421),
    (2491823901, 1928374191),
    (1928374191, 2491823901),
    (3918274191, 1029384751),
    (1029384751, 3918274191),
    (2938471921, 4019283741),
    (4019283741, 2938471921),
    (1938472911, 2039481721),
    (2039481721, 1938472911),
    (3049581921, 1928374651),
    (1928374651, 3049581921),
    (2938471021, 3928174651),
    (3928174651, 2938471021),
    (1827364519, 2938475619),
    (2938475619, 1827364519),
    (3847562911, 1928374653),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneBlock {
    pub start_line: u32,
    pub original_line: u32,
    pub line_span: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClonePair {
    pub file_a: u32,
    pub file_b: u32,
    pub similarity: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemporalCouplingPair {
    pub file_a: u32,
    pub file_b: u32,
    pub shared_commits: u32,
    pub commits_a: u32,
    pub commits_b: u32,
    pub jaccard_similarity: f64,
}

/// Compute 32-bit FNV-1a hash of a UTF-16 sequence (matching JS hashString32)
pub fn compute_string_hash_32(s: &str) -> u32 {
    let mut hash = FNV1A_32_OFFSET_BASIS;
    for c in s.encode_utf16() {
        hash ^= c as u32;
        hash = hash.wrapping_mul(FNV1A_32_PRIME);
    }
    hash
}

const FNV_OFFSET_BASIS_64: u64 = 0xcbf29ce484222325;
const FNV_PRIME_64: u64 = 0x100000001b3;

/// Compute 64-bit FNV-1a hash of a UTF-16 sequence matching JS fnv1a64
pub fn compute_string_hash_64(s: &str) -> u64 {
    let mut hash = FNV_OFFSET_BASIS_64;
    for code in s.encode_utf16() {
        hash ^= code as u64;
        hash = hash.wrapping_mul(FNV_PRIME_64);
    }
    hash
}

/// Compute 64-bit SimHash fingerprint from tokens
pub fn compute_simhash_64(tokens: &[String]) -> u64 {
    if tokens.is_empty() {
        return 0;
    }

    let mut weights = [0i32; 64];
    for token in tokens {
        let h = compute_string_hash_64(token);
        for (b, weight) in weights.iter_mut().enumerate() {
            let bit = (h >> b) & 1;
            if bit == 1 {
                *weight += 1;
            } else {
                *weight -= 1;
            }
        }
    }

    let mut fingerprint = 0u64;
    for (b, &weight) in weights.iter().enumerate() {
        if weight > 0 {
            fingerprint |= 1u64 << b;
        }
    }

    fingerprint
}

/// Compute SimHash-64 fingerprint and return as 16-character lowercase hex string
pub fn compute_simhash_64_hex(tokens: &[String]) -> String {
    format!("{:016x}", compute_simhash_64(tokens))
}

/// Calculate SimHash Hamming similarity via 64-bit hardware POPCNT instruction
pub fn calculate_simhash_hamming_similarity(hash_a: u64, hash_b: u64) -> f64 {
    let diff = hash_a ^ hash_b;
    if diff == 0 {
        return 1.0;
    }
    let distance = diff.count_ones();
    let sim = 1.0 - (distance as f64) / 64.0;
    let clamped = sim.clamp(0.0, 1.0);
    (clamped * 1e6).round() / 1e6
}

/// Parse hex string or decimal string into u64
pub fn parse_u64_fingerprint(s: &str) -> u64 {
    let trimmed = s.trim();
    if let Some(stripped) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u64::from_str_radix(stripped, 16).unwrap_or(0)
    } else {
        trimmed
            .parse::<u64>()
            .unwrap_or_else(|_| u64::from_str_radix(trimmed, 16).unwrap_or(0))
    }
}

/// Extract 3-gram sparse token frequency vector
pub fn extract_token_trigrams(tokens: &[String]) -> HashMap<String, u32> {
    let mut map = HashMap::new();
    if tokens.len() < 3 {
        return map;
    }
    for i in 0..(tokens.len() - 2) {
        let key = format!("{} {} {}", tokens[i], tokens[i + 1], tokens[i + 2]);
        *map.entry(key).or_insert(0) += 1;
    }
    map
}

fn extract_token_trigram_hashes(tokens: &[String]) -> HashMap<(u64, u64, u64), u32> {
    let mut map = HashMap::new();
    if tokens.len() < 3 {
        return map;
    }
    let hashes: Vec<u64> = tokens.iter().map(|t| compute_string_hash_64(t)).collect();
    for i in 0..(hashes.len() - 2) {
        let key = (hashes[i], hashes[i + 1], hashes[i + 2]);
        *map.entry(key).or_insert(0) += 1;
    }
    map
}

fn trigram_dot_product(
    smaller: &HashMap<(u64, u64, u64), u32>,
    larger: &HashMap<(u64, u64, u64), u32>,
) -> f64 {
    let mut dot_product = 0.0;
    for (key, &count_a) in smaller {
        if let Some(&count_b) = larger.get(key) {
            dot_product += (count_a as f64) * (count_b as f64);
        }
    }
    dot_product
}

fn sum_trigram_squares(map: &HashMap<(u64, u64, u64), u32>) -> f64 {
    let mut sum_sq = 0.0;
    for &val in map.values() {
        let f_val = val as f64;
        sum_sq += f_val * f_val;
    }
    sum_sq
}

/// Calculate cosine similarity between two token arrays using 3-gram feature vectors
pub fn calculate_trigram_cosine_similarity(tokens_a: &[String], tokens_b: &[String]) -> f64 {
    if tokens_a.len() < 3 || tokens_b.len() < 3 {
        return 0.0;
    }
    let map_a = extract_token_trigram_hashes(tokens_a);
    let map_b = extract_token_trigram_hashes(tokens_b);
    if map_a.is_empty() || map_b.is_empty() {
        return 0.0;
    }

    let (smaller, larger) = if map_a.len() <= map_b.len() {
        (&map_a, &map_b)
    } else {
        (&map_b, &map_a)
    };

    let dot_product = trigram_dot_product(smaller, larger);
    if dot_product <= 0.0 {
        return 0.0;
    }

    let denom = sum_trigram_squares(&map_a).sqrt() * sum_trigram_squares(&map_b).sqrt();
    if denom <= 0.0 {
        return 0.0;
    }

    let clamped = (dot_product / denom).clamp(0.0, 1.0);
    (clamped * 1e6).round() / 1e6
}

/// Counts duplicated non-blank lines in source content matching JS countDuplicateLines
pub fn count_duplicate_lines(content: &str) -> u32 {
    if content.is_empty() {
        return 0;
    }

    let mut counts: HashMap<u32, u32> = HashMap::new();
    let mut hash = FNV1A_32_OFFSET_BASIS;
    let mut is_blank = true;

    for code in content.encode_utf16() {
        if code == 10 {
            // '\n'
            if !is_blank {
                *counts.entry(hash).or_insert(0) += 1;
            }
            hash = FNV1A_32_OFFSET_BASIS;
            is_blank = true;
        } else {
            if code != 32 && code != 9 && code != 13 {
                // Not ' ', '\t', '\r'
                is_blank = false;
            }
            hash ^= code as u32;
            hash = hash.wrapping_mul(FNV1A_32_PRIME);
        }
    }

    if !is_blank {
        *counts.entry(hash).or_insert(0) += 1;
    }

    let mut duplicated = 0u32;
    for &count in counts.values() {
        if count > 1 {
            duplicated += count - 1;
        }
    }

    duplicated
}

const fn extract_hash_a() -> [u32; MINHASH_PERMUTATIONS] {
    let mut out = [0u32; MINHASH_PERMUTATIONS];
    let mut i = 0usize;
    while i < MINHASH_PERMUTATIONS {
        out[i] = HASH_COEFFS[i].0;
        i += 1;
    }
    out
}

const fn extract_hash_b() -> [u32; MINHASH_PERMUTATIONS] {
    let mut out = [0u32; MINHASH_PERMUTATIONS];
    let mut i = 0usize;
    while i < MINHASH_PERMUTATIONS {
        out[i] = HASH_COEFFS[i].1;
        i += 1;
    }
    out
}

const HASH_A: [u32; MINHASH_PERMUTATIONS] = extract_hash_a();
const HASH_B: [u32; MINHASH_PERMUTATIONS] = extract_hash_b();

const MAX_LSH_BUCKET_SIZE: usize = 128;

mod rolling_clone;

#[cfg(test)]
use rolling_clone::MeaningfulLine;
use rolling_clone::{collect_meaningful_lines, find_first_rolling_clone};

/// Detects intra-file duplicate code blocks matching HYG-CLN-001 in hygiene.ts
pub fn detect_clone_blocks(content: &str, min_clone_lines: u32) -> Vec<CloneBlock> {
    let min_k = min_clone_lines as usize;
    if min_k == 0 || content.is_empty() {
        return Vec::new();
    }
    let meaningful_lines = collect_meaningful_lines(content);
    if meaningful_lines.len() < min_k * 2 {
        return Vec::new();
    }
    find_first_rolling_clone(&meaningful_lines, min_k, min_clone_lines)
        .into_iter()
        .collect()
}

fn build_minhash_shingles(meaningful_hashes: &[u32]) -> Vec<u32> {
    if meaningful_hashes.len() < 3 {
        return meaningful_hashes.to_vec();
    }
    let mut shingles = Vec::with_capacity(meaningful_hashes.len() - 2);
    for idx in 0..=meaningful_hashes.len() - 3 {
        let shingle = meaningful_hashes[idx]
            .wrapping_mul(961)
            .wrapping_add(meaningful_hashes[idx + 1].wrapping_mul(31))
            .wrapping_add(meaningful_hashes[idx + 2]);
        shingles.push(shingle);
    }
    shingles
}

#[inline]
fn update_minhash_block8(sig: &mut [u32; MINHASH_PERMUTATIONS], base: usize, shingle: u32) {
    let a = &HASH_A[base..base + 8];
    let b = &HASH_B[base..base + 8];
    let s = &mut sig[base..base + 8];
    for lane in 0..8 {
        let h = a[lane].wrapping_mul(shingle).wrapping_add(b[lane]);
        if h < s[lane] {
            s[lane] = h;
        }
    }
}

/// Computes a 64-dimension MinHash signature vector for a source file
pub fn compute_minhash(content: &str, num_perm: usize) -> Vec<u32> {
    let num_hashes = num_perm.min(MINHASH_PERMUTATIONS);
    let mut sig = [u32::MAX; MINHASH_PERMUTATIONS];
    let meaningful_hashes: Vec<u32> = collect_meaningful_lines(content)
        .into_iter()
        .map(|line| line.hash32)
        .collect();

    if meaningful_hashes.is_empty() {
        return sig[..num_hashes].to_vec();
    }

    let shingles = build_minhash_shingles(&meaningful_hashes);
    let full_blocks = num_hashes / 8;
    let tail_start = full_blocks * 8;
    for &shingle in &shingles {
        for block in 0..full_blocks {
            update_minhash_block8(&mut sig, block * 8, shingle);
        }
        for perm_idx in tail_start..num_hashes {
            let h = HASH_A[perm_idx]
                .wrapping_mul(shingle)
                .wrapping_add(HASH_B[perm_idx]);
            if h < sig[perm_idx] {
                sig[perm_idx] = h;
            }
        }
    }

    sig[..num_hashes].to_vec()
}

fn push_slice_pairs(slice: &[u32], candidates: &mut Vec<u64>) {
    for first_idx in 0..slice.len() {
        let a = slice[first_idx];
        for &b in &slice[(first_idx + 1)..] {
            let file_a = u64::from(a.min(b));
            let file_b = u64::from(a.max(b));
            candidates.push((file_a << 32) | file_b);
        }
    }
}

fn push_bucket_pairs(bucket: &[u32], candidates: &mut Vec<u64>) {
    if bucket.len() < 2 {
        return;
    }
    if bucket.len() <= MAX_LSH_BUCKET_SIZE {
        push_slice_pairs(bucket, candidates);
        return;
    }

    let stride = bucket.len().div_ceil(MAX_LSH_BUCKET_SIZE);
    let mut sampled = [0u32; MAX_LSH_BUCKET_SIZE];
    let mut count = 0usize;
    for &item in bucket.iter().step_by(stride) {
        if count >= MAX_LSH_BUCKET_SIZE {
            break;
        }
        sampled[count] = item;
        count += 1;
    }
    push_slice_pairs(&sampled[..count], candidates);
}

fn collect_lsh_candidates(
    signatures: &[Vec<u32>],
    num_bands: usize,
    rows_per_band: usize,
) -> Vec<u64> {
    let mut candidates: Vec<u64> = Vec::new();
    let mut buckets: FxHashMap<u32, Vec<u32>> = FxHashMap::default();

    for band in 0..num_bands {
        let start = band * rows_per_band;
        let end = start + rows_per_band;
        for (file_idx, sig) in signatures.iter().enumerate() {
            if sig.len() < end {
                continue;
            }
            let mut band_hash = FNV1A_32_OFFSET_BASIS;
            for &val in &sig[start..end] {
                band_hash ^= val;
                band_hash = band_hash.wrapping_mul(FNV1A_32_PRIME);
            }
            buckets.entry(band_hash).or_default().push(file_idx as u32);
        }
        for bucket in buckets.values() {
            push_bucket_pairs(bucket, &mut candidates);
        }
        buckets.clear();
    }
    candidates.sort_unstable();
    candidates.dedup();
    candidates
}

fn verify_lsh_candidate(
    signatures: &[Vec<u32>],
    pair_key: u64,
    threshold: f64,
) -> Option<ClonePair> {
    let file_a = (pair_key >> 32) as u32;
    let file_b = (pair_key & 0xFFFF_FFFF) as u32;
    let sig_a = &signatures[file_a as usize];
    let sig_b = &signatures[file_b as usize];
    let total = sig_a.len().min(sig_b.len());
    if total == 0 {
        return None;
    }

    let matches = sig_a[..total]
        .iter()
        .zip(&sig_b[..total])
        .filter(|(left, right)| left == right)
        .count();

    let similarity = matches as f64 / total as f64;
    if similarity < threshold {
        return None;
    }
    Some(ClonePair {
        file_a,
        file_b,
        similarity,
    })
}

/// Locality Sensitive Hashing (LSH) candidate pair detection across file signatures
pub fn find_clone_pairs(signatures: &[Vec<u32>], threshold: f64) -> Vec<ClonePair> {
    if signatures.len() < 2 {
        return Vec::new();
    }
    let num_bands = 16usize;
    let rows_per_band = signatures[0].len() / num_bands;
    if rows_per_band == 0 {
        return Vec::new();
    }

    let candidates = collect_lsh_candidates(signatures, num_bands, rows_per_band);
    let mut pairs: Vec<ClonePair> = candidates
        .into_iter()
        .filter_map(|pair_key| verify_lsh_candidate(signatures, pair_key, threshold))
        .collect();

    pairs.sort_by(|p1, p2| {
        p2.similarity
            .partial_cmp(&p1.similarity)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    pairs
}

/// Compute pairwise co-change frequencies and Jaccard similarity between files
/// from commit changesets.
///
/// Changesets is a slice of file ID vectors.
/// Each inner vector contains file IDs changed in a commit.
/// Only file pairs with shared commits >= `min_shared` and Jaccard similarity >= `min_jaccard`
/// are returned, sorted descending by Jaccard similarity, then descending by shared commits,
/// then ascending by file_a, then ascending by file_b.
pub fn compute_temporal_coupling(
    changesets: &[Vec<u32>],
    min_shared: u32,
    min_jaccard: f64,
) -> Vec<TemporalCouplingPair> {
    if changesets.is_empty() {
        return Vec::new();
    }
    let (file_commit_counts, pair_shared_counts) = accumulate_changeset_frequencies(changesets);
    filter_and_sort_temporal_pairs(
        &file_commit_counts,
        pair_shared_counts,
        min_shared,
        min_jaccard,
    )
}

fn accumulate_changeset_frequencies(
    changesets: &[Vec<u32>],
) -> (FxHashMap<u32, u32>, FxHashMap<u64, u32>) {
    let mut file_commit_counts: FxHashMap<u32, u32> = FxHashMap::default();
    let mut pair_shared_counts: FxHashMap<u64, u32> = FxHashMap::default();
    let mut scratch_unique: Vec<u32> = Vec::new();

    for cs in changesets {
        if cs.is_empty() {
            continue;
        }

        scratch_unique.clear();
        scratch_unique.extend_from_slice(cs);
        scratch_unique.sort_unstable();
        scratch_unique.dedup();

        if scratch_unique.len() == 1 {
            *file_commit_counts.entry(scratch_unique[0]).or_insert(0) += 1;
            continue;
        }

        for &file_id in &scratch_unique {
            *file_commit_counts.entry(file_id).or_insert(0) += 1;
        }

        let len = scratch_unique.len();
        for i in 0..len {
            let file_a = u64::from(scratch_unique[i]);
            for &file_b_u32 in scratch_unique.iter().skip(i + 1) {
                let key = (file_a << 32) | u64::from(file_b_u32);
                *pair_shared_counts.entry(key).or_insert(0) += 1;
            }
        }
    }

    (file_commit_counts, pair_shared_counts)
}

fn filter_and_sort_temporal_pairs(
    file_commit_counts: &FxHashMap<u32, u32>,
    pair_shared_counts: FxHashMap<u64, u32>,
    min_shared: u32,
    min_jaccard: f64,
) -> Vec<TemporalCouplingPair> {
    let mut pairs = Vec::new();
    for (pair_key, shared_commits) in pair_shared_counts {
        if shared_commits < min_shared {
            continue;
        }
        let file_a = (pair_key >> 32) as u32;
        let file_b = (pair_key & 0xFFFF_FFFF) as u32;

        let commits_a = *file_commit_counts.get(&file_a).unwrap_or(&0);
        let commits_b = *file_commit_counts.get(&file_b).unwrap_or(&0);
        let union_count = commits_a + commits_b - shared_commits;
        if union_count == 0 {
            continue;
        }

        let jaccard = (shared_commits as f64) / (union_count as f64);
        let jaccard_rounded = (jaccard * 10000.0).round() / 10000.0;
        if jaccard_rounded < min_jaccard {
            continue;
        }

        pairs.push(TemporalCouplingPair {
            file_a,
            file_b,
            shared_commits,
            commits_a,
            commits_b,
            jaccard_similarity: jaccard_rounded,
        });
    }

    pairs.sort_by(|a, b| {
        b.jaccard_similarity
            .partial_cmp(&a.jaccard_similarity)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.shared_commits.cmp(&a.shared_commits))
            .then_with(|| a.file_a.cmp(&b.file_a))
            .then_with(|| a.file_b.cmp(&b.file_b))
    });

    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_count_duplicate_lines() {
        let code = "const a = 1;\nconst b = 2;\nconst a = 1;\n\nconst a = 1;\n";
        assert_eq!(count_duplicate_lines(code), 2);
    }

    #[test]
    fn test_detect_clone_blocks() {
        let mut lines = Vec::new();
        for i in 0..6 {
            lines.push(format!("    do_action_{}();", i));
        }
        lines.push("    intermediate_call();".to_string());
        for i in 0..6 {
            lines.push(format!("    do_action_{}();", i));
        }
        let code = lines.join("\n");
        let clones = detect_clone_blocks(&code, 6);
        assert_eq!(clones.len(), 1);
        assert_eq!(clones[0].original_line, 1);
        assert_eq!(clones[0].start_line, 8);
        assert_eq!(clones[0].line_span, 6);
    }

    #[test]
    fn test_minhash_and_lsh_pairs() {
        let code_a = "fn foo() {\n    let x = 1;\n    let y = 2;\n    let z = x + y;\n}\n";
        let code_b = "fn foo() {\n    let x = 1;\n    let y = 2;\n    let z = x + y;\n}\n";
        let code_c = "fn bar() {\n    let name = \"hello\";\n    println!(\"{}\", name);\n}\n";

        let sig_a = compute_minhash(code_a, 64);
        let sig_b = compute_minhash(code_b, 64);
        let sig_c = compute_minhash(code_c, 64);

        assert_eq!(sig_a, sig_b);

        let pairs = find_clone_pairs(&[sig_a, sig_b, sig_c], 0.8);
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].file_a, 0);
        assert_eq!(pairs[0].file_b, 1);
        assert!((pairs[0].similarity - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_empty_and_trivial_clone() {
        assert_eq!(count_duplicate_lines(""), 0);
        assert_eq!(count_duplicate_lines("   \n\n\t\n"), 0);
        assert!(detect_clone_blocks("", 3).is_empty());
        assert!(detect_clone_blocks("const a = 1;", 3).is_empty());

        let sig = compute_minhash("", 64);
        assert_eq!(sig.len(), 64);
    }

    #[test]
    fn test_lsh_threshold_filtering() {
        let mut lines_base = Vec::new();
        for i in 0..20 {
            lines_base.push(format!("    let var_{} = compute_val({});", i, i));
        }
        let mut lines_similar = lines_base.clone();
        lines_similar[10] = "    let var_10 = compute_val_modified(10);".to_string();

        let code_base = lines_base.join("\n");
        let code_similar = lines_similar.join("\n");
        let code_diff = "class UnrelatedClass {\n    private id = 1;\n}\n";

        let sig_1 = compute_minhash(&code_base, 64);
        let sig_2 = compute_minhash(&code_similar, 64);
        let sig_3 = compute_minhash(code_diff, 64);

        let high_thresh = find_clone_pairs(&[sig_1.clone(), sig_2.clone(), sig_3.clone()], 0.99);
        assert!(high_thresh.is_empty());

        let med_thresh = find_clone_pairs(&[sig_1, sig_2, sig_3], 0.6);
        assert_eq!(med_thresh.len(), 1);
    }

    #[test]
    fn test_minhash_permutation_counts() {
        let code = "const tokenA = 100;\nconst tokenB = 200;\n";
        assert_eq!(compute_minhash(code, 16).len(), 16);
        assert_eq!(compute_minhash(code, 32).len(), 32);
        assert_eq!(compute_minhash(code, 64).len(), 64);
    }

    #[test]
    fn test_clone_blocks_min_span_boundary() {
        let code = "a();\nb();\nc();\nx();\na();\nb();\nc();\n";
        let clones_3 = detect_clone_blocks(code, 3);
        assert_eq!(clones_3.len(), 1);

        let clones_4 = detect_clone_blocks(code, 4);
        assert!(clones_4.is_empty());
    }

    #[test]
    fn test_lsh_empty_and_single_signature() {
        assert!(find_clone_pairs(&[], 0.8).is_empty());
        let single_sig = vec![1, 2, 3, 4];
        assert!(find_clone_pairs(&[single_sig], 0.8).is_empty());
    }

    #[test]
    fn test_detect_clone_blocks_overlapping_prevention() {
        let code = "x();\nx();\nx();\nx();\nx();\nx();\n";
        let clones = detect_clone_blocks(code, 3);
        assert!(!clones.is_empty());
        for clone in &clones {
            assert!(clone.start_line >= clone.original_line + clone.line_span);
        }
    }

    #[test]
    fn test_simhash_64_and_hamming_similarity() {
        let tokens_a: Vec<String> = vec![
            "function", "add", "(", "a", ",", "b", ")", "{", "return", "a", "+", "b", ";", "}",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let tokens_b: Vec<String> = vec![
            "function", "sum", "(", "a", ",", "b", ")", "{", "return", "a", "+", "b", ";", "}",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let h_a_hex = compute_simhash_64_hex(&tokens_a);
        let h_b_hex = compute_simhash_64_hex(&tokens_b);
        assert_eq!(h_a_hex, "af63f44c86018c8c");
        assert_eq!(h_b_hex, "af63b44c86018c88");

        let h_a = compute_simhash_64(&tokens_a);
        let h_b = compute_simhash_64(&tokens_b);
        let sim = calculate_simhash_hamming_similarity(h_a, h_b);
        assert_eq!(sim, 0.96875);

        let trigram_cos_sim = calculate_trigram_cosine_similarity(&tokens_a, &tokens_b);
        assert_eq!(trigram_cos_sim, 0.833333);
    }

    #[test]
    fn test_temporal_coupling() {
        let changesets = vec![
            vec![1, 2, 3],
            vec![1, 2],
            vec![1, 2, 4],
            vec![3, 4],
            vec![5],
        ];

        // 1 & 2 appear together in 3 commits: [1,2,3], [1,2], [1,2,4]
        // 1 appears in 3 commits.
        // 2 appears in 3 commits.
        // union(1, 2) = 3 + 3 - 3 = 3.
        // Jaccard(1, 2) = 3 / 3 = 1.0.
        // 1 & 3 appear in 1 commit ([1,2,3]).
        // 3 appears in 2 commits ([1,2,3], [3,4]).
        // union(1, 3) = 3 + 2 - 1 = 4. Jaccard = 1/4 = 0.25.

        let pairs = compute_temporal_coupling(&changesets, 2, 0.5);
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].file_a, 1);
        assert_eq!(pairs[0].file_b, 2);
        assert_eq!(pairs[0].shared_commits, 3);
        assert_eq!(pairs[0].commits_a, 3);
        assert_eq!(pairs[0].commits_b, 3);
        assert!((pairs[0].jaccard_similarity - 1.0).abs() < 1e-4);

        // With min_shared = 1, min_jaccard = 0.2
        let all_pairs = compute_temporal_coupling(&changesets, 1, 0.2);
        assert!(all_pairs.len() >= 3);
        assert_eq!(all_pairs[0].file_a, 1);
        assert_eq!(all_pairs[0].file_b, 2);
    }

    #[test]
    fn test_rolling_clone_rejects_32bit_hash_false_positive_and_lsh_caps_giant_bucket() {
        let lines = vec![
            MeaningfulLine {
                line_num: 1,
                hash32: 0x1234_5678,
                hash64: 1,
                text: "alpha_1();",
            },
            MeaningfulLine {
                line_num: 2,
                hash32: 0x9ABC_DEF0,
                hash64: 2,
                text: "alpha_2();",
            },
            MeaningfulLine {
                line_num: 3,
                hash32: 0x0FED_CBA9,
                hash64: 3,
                text: "alpha_3();",
            },
            MeaningfulLine {
                line_num: 4,
                hash32: 0x1234_5678,
                hash64: 4,
                text: "beta_1();",
            },
            MeaningfulLine {
                line_num: 5,
                hash32: 0x9ABC_DEF0,
                hash64: 5,
                text: "beta_2();",
            },
            MeaningfulLine {
                line_num: 6,
                hash32: 0x0FED_CBA9,
                hash64: 6,
                text: "beta_3();",
            },
            MeaningfulLine {
                line_num: 7,
                hash32: 0x1234_5678,
                hash64: 1,
                text: "alpha_1();",
            },
            MeaningfulLine {
                line_num: 8,
                hash32: 0x9ABC_DEF0,
                hash64: 2,
                text: "alpha_2();",
            },
            MeaningfulLine {
                line_num: 9,
                hash32: 0x0FED_CBA9,
                hash64: 3,
                text: "alpha_3();",
            },
        ];
        let found = find_first_rolling_clone(&lines, 3, 3).expect("true clone at line 7");
        assert_eq!(found.original_line, 1);
        assert_eq!(found.start_line, 7);

        let identical_sigs = vec![vec![7u32; 64]; 300];
        let pairs = find_clone_pairs(&identical_sigs, 0.9);
        assert!(!pairs.is_empty());
        assert!(pairs.len() <= MAX_LSH_BUCKET_SIZE * (MAX_LSH_BUCKET_SIZE - 1) / 2);
    }
}
