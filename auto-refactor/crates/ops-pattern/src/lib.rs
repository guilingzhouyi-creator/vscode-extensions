//! Module: Native Acceleration Kernel — Multi-Pattern Search
//! Crate: ops-pattern
//! Architecture Role: Fast line-aware multi-pattern search operator
//! for forbidden tokens, imports, and AST pattern anchors.

pub mod preflight;
pub mod secrets;
pub mod simd;
pub use preflight::{
    scan_builtin_preflight, FilePreflightSummary, PREFLIGHT_BIT_CLIENT_EXPOSURE,
    PREFLIGHT_BIT_COMMENTS, PREFLIGHT_BIT_COMPLEXITY, PREFLIGHT_BIT_CONCURRENCY,
    PREFLIGHT_BIT_DATA_ARCHITECTURE, PREFLIGHT_BIT_FRONTEND, PREFLIGHT_BIT_SECRETS,
    PREFLIGHT_BIT_VSCODE,
};
pub use secrets::{
    calculate_shannon_entropy, scan_secrets_native, SecretFinding, SecretScanOptions,
};
pub use simd::{count_lines_and_non_blank_simd, PreflightTeddy16};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternMatch {
    pub pattern: String,
    pub line: u32,
    pub column: u32,
    pub match_text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BumpyRoadResult {
    pub bumpy_score: f64,
    pub is_bumpy: bool,
    pub mean_depth: f64,
    pub variance_depth: f64,
    pub spikes_count: u32,
}

fn check_teddy_bucket(
    bytes: &[u8],
    hit: usize,
    bucket: usize,
    teddy: &PreflightTeddy16,
    pat_slices: &[&[u8]],
    active: &mut [bool],
    remaining: &mut usize,
) -> bool {
    let mut all_active = true;
    for &pat_idx in teddy.bucket_patterns(bucket) {
        if active[pat_idx] {
            continue;
        }
        if bytes[hit..].starts_with(pat_slices[pat_idx]) {
            active[pat_idx] = true;
            *remaining -= 1;
        } else {
            all_active = false;
        }
    }
    all_active
}

fn find_active_patterns_teddy(bytes: &[u8], patterns: &[String]) -> Option<Vec<String>> {
    if patterns.iter().any(|p| !p.is_empty() && p.len() < 2) {
        return None;
    }
    let non_empty: Vec<&String> = patterns.iter().filter(|p| !p.is_empty()).collect();
    if non_empty.len() < 2 {
        return None;
    }
    let pat_slices: Vec<&[u8]> = non_empty.iter().map(|p| p.as_bytes()).collect();
    let teddy = PreflightTeddy16::build(&pat_slices)?;

    let mut active = vec![false; non_empty.len()];
    let mut active_buckets_mask = 0u16;
    for b in 0..16 {
        if !teddy.bucket_patterns(b).is_empty() {
            active_buckets_mask |= 1u16 << b;
        }
    }
    let mut remaining = non_empty.len();
    let mut pos = 0usize;
    while remaining > 0 {
        let Some((hit, mask)) = teddy.find_candidate(bytes, pos) else {
            break;
        };
        let mut relevant = mask & active_buckets_mask;
        while relevant != 0 {
            let b = relevant.trailing_zeros() as usize;
            relevant &= relevant - 1;
            if check_teddy_bucket(
                bytes,
                hit,
                b,
                &teddy,
                &pat_slices,
                &mut active,
                &mut remaining,
            ) {
                active_buckets_mask &= !(1u16 << b);
            }
        }
        pos = hit + 1;
    }

    Some(
        non_empty
            .into_iter()
            .enumerate()
            .filter(|&(i, _)| active[i])
            .map(|(_, p)| p.clone())
            .collect(),
    )
}

fn has_any_pattern_teddy(bytes: &[u8], patterns: &[String]) -> Option<bool> {
    if patterns.iter().any(|p| !p.is_empty() && p.len() < 2) {
        return None;
    }
    let pat_slices: Vec<&[u8]> = patterns
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| p.as_bytes())
        .collect();
    if pat_slices.len() < 2 {
        return None;
    }
    let teddy = PreflightTeddy16::build(&pat_slices)?;
    let mut pos = 0usize;
    while let Some((hit, mut mask)) = teddy.find_candidate(bytes, pos) {
        while mask != 0 {
            let b = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            if teddy
                .bucket_patterns(b)
                .iter()
                .any(|&p| bytes[hit..].starts_with(pat_slices[p]))
            {
                return Some(true);
            }
        }
        pos = hit + 1;
    }
    Some(false)
}

pub fn run_fast_pattern_match(source_text: &str, patterns: &[String]) -> Vec<PatternMatch> {
    let mut results = Vec::new();
    if source_text.is_empty() || patterns.is_empty() {
        return results;
    }

    if source_text.len() >= 512 && patterns.len() > 1 {
        let active_patterns = find_active_patterns_teddy(source_text.as_bytes(), patterns)
            .unwrap_or_else(|| {
                patterns
                    .iter()
                    .filter(|p| !p.is_empty() && source_text.contains(p.as_str()))
                    .cloned()
                    .collect()
            });
        if active_patterns.is_empty() {
            return results;
        }
        if active_patterns.len() == 1 {
            match_single_pattern(source_text, &active_patterns[0], &mut results);
            return results;
        }
        match_multi_patterns(source_text, &active_patterns, &mut results);
        results.sort_by(|a, b| {
            a.line
                .cmp(&b.line)
                .then_with(|| a.column.cmp(&b.column))
                .then_with(|| a.pattern.cmp(&b.pattern))
        });
        return results;
    }

    if patterns.len() == 1 {
        match_single_pattern(source_text, &patterns[0], &mut results);
    } else {
        match_multi_patterns(source_text, patterns, &mut results);
    }

    if patterns.len() > 1 {
        results.sort_by(|a, b| {
            a.line
                .cmp(&b.line)
                .then_with(|| a.column.cmp(&b.column))
                .then_with(|| a.pattern.cmp(&b.pattern))
        });
    }

    results
}

fn match_single_pattern(source_text: &str, pattern: &str, results: &mut Vec<PatternMatch>) {
    if pattern.is_empty() || (source_text.len() >= 512 && !source_text.contains(pattern)) {
        return;
    }
    let pat_len = pattern.len().max(1);
    for (line_idx, line) in source_text.lines().enumerate() {
        let line_num = (line_idx + 1) as u32;
        let mut start_idx = 0;
        while let Some(pos) = line[start_idx..].find(pattern) {
            let actual_col = (start_idx + pos + 1) as u32;
            results.push(PatternMatch {
                pattern: pattern.to_string(),
                line: line_num,
                column: actual_col,
                match_text: pattern.to_string(),
            });
            start_idx += pos + pat_len;
            if start_idx >= line.len() {
                break;
            }
        }
    }
}

/// Reports whether any of `patterns` occurs in `source_text`.
///
/// Answers the existence question without building a match record, using a single-pass
/// `PreflightTeddy16` prefilter + exact verification when `patterns.len() >= 2` and all
/// non-empty patterns have length >= 2, falling back to `str::contains` otherwise.
pub fn has_any_pattern(source_text: &str, patterns: &[String]) -> bool {
    if source_text.is_empty() || patterns.is_empty() {
        return false;
    }
    if let Some(hit) = has_any_pattern_teddy(source_text.as_bytes(), patterns) {
        return hit;
    }
    patterns
        .iter()
        .any(|pattern| !pattern.is_empty() && source_text.contains(pattern.as_str()))
}

struct PatternCandidate<'a> {
    pattern: &'a String,
    bytes: &'a [u8],
    needle_byte: u8,
    needle_offset: usize,
    min_len: usize,
}

const fn build_byte_rarity_lut() -> [u8; 256] {
    let mut lut = [2u8; 256];
    let groups: &[(&[u8], u8)] = &[
        (b"zZqQxXjJ", 1),
        (b"kKvVwW", 5),
        (b"bByYpP", 10),
        (b"_$@#`%^&|~", 15),
        (b"fFgGmMhH", 20),
        (b"0123456789", 25),
        (b"uUcCdDlL", 30),
        (b"rRnNsS", 45),
        (b"-+/*=<>!?:", 50),
        (b"oOiIaA", 60),
        (b"tTeE", 75),
        (b".,;()[]{}", 85),
        (b" \t\r\n\"'", 100),
    ];
    let mut group_idx = 0usize;
    while group_idx < groups.len() {
        let (bytes, rarity) = groups[group_idx];
        let mut byte_idx = 0usize;
        while byte_idx < bytes.len() {
            lut[bytes[byte_idx] as usize] = rarity;
            byte_idx += 1;
        }
        group_idx += 1;
    }
    lut
}

const BYTE_RARITY_LUT: [u8; 256] = build_byte_rarity_lut();

#[inline(always)]
fn byte_rarity(b: u8) -> u8 {
    BYTE_RARITY_LUT[b as usize]
}

fn select_rarest_byte(bytes: &[u8]) -> (u8, usize) {
    let mut best_byte = bytes[0];
    let mut best_offset = 0usize;
    let mut best_rarity = byte_rarity(best_byte);
    for (idx, &b) in bytes.iter().enumerate().skip(1) {
        let rarity = byte_rarity(b);
        if rarity < best_rarity {
            best_rarity = rarity;
            best_byte = b;
            best_offset = idx;
        }
    }
    (best_byte, best_offset)
}

#[inline(always)]
fn chunk8_hits_mask(chunk: &[u8; 8], mask: &[bool; 256]) -> bool {
    mask[chunk[0] as usize]
        || mask[chunk[1] as usize]
        || mask[chunk[2] as usize]
        || mask[chunk[3] as usize]
        || mask[chunk[4] as usize]
        || mask[chunk[5] as usize]
        || mask[chunk[6] as usize]
        || mask[chunk[7] as usize]
}

#[inline(always)]
fn has_any_candidate_byte(bytes: &[u8], mask: &[bool; 256]) -> bool {
    let (chunks, remainder) = bytes.as_chunks::<8>();
    if chunks.iter().any(|chunk| chunk8_hits_mask(chunk, mask)) {
        return true;
    }
    remainder.iter().any(|&b| mask[b as usize])
}

fn build_pattern_candidates(patterns: &[String]) -> Vec<PatternCandidate<'_>> {
    patterns
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| {
            let bytes = p.as_bytes();
            let (needle_byte, needle_offset) = select_rarest_byte(bytes);
            PatternCandidate {
                pattern: p,
                bytes,
                needle_byte,
                needle_offset,
                min_len: bytes.len(),
            }
        })
        .collect()
}

fn try_match_candidate_at(
    line_bytes: &[u8],
    line_num: u32,
    col: usize,
    cand: &PatternCandidate<'_>,
    min_col: usize,
    results: &mut Vec<PatternMatch>,
) -> Option<usize> {
    if col < cand.needle_offset {
        return None;
    }
    let start_col = col - cand.needle_offset;
    if start_col < min_col || line_bytes.len() - start_col < cand.min_len {
        return None;
    }
    if &line_bytes[start_col..start_col + cand.min_len] != cand.bytes {
        return None;
    }
    results.push(PatternMatch {
        pattern: cand.pattern.clone(),
        line: line_num,
        column: (start_col + 1) as u32,
        match_text: cand.pattern.clone(),
    });
    Some(start_col + cand.min_len.max(1))
}

#[inline]
fn has_bitmask_block_miss(line_bytes: &[u8], col: usize, needle_bitmask: &[u64; 256]) -> bool {
    if col + 8 > line_bytes.len() {
        return false;
    }
    let combined = needle_bitmask[line_bytes[col] as usize]
        | needle_bitmask[line_bytes[col + 1] as usize]
        | needle_bitmask[line_bytes[col + 2] as usize]
        | needle_bitmask[line_bytes[col + 3] as usize]
        | needle_bitmask[line_bytes[col + 4] as usize]
        | needle_bitmask[line_bytes[col + 5] as usize]
        | needle_bitmask[line_bytes[col + 6] as usize]
        | needle_bitmask[line_bytes[col + 7] as usize];
    combined == 0
}

fn match_bitmask_column(
    line_bytes: &[u8],
    line_num: u32,
    col: usize,
    mut bits: u64,
    candidates: &[PatternCandidate<'_>],
    next_allowed: &mut [(u32, usize)],
    results: &mut Vec<PatternMatch>,
) {
    while bits != 0 {
        let idx = bits.trailing_zeros() as usize;
        bits &= bits - 1;
        let (last_line, allowed_col) = next_allowed[idx];
        let min_col = if last_line == line_num {
            allowed_col
        } else {
            0
        };
        if let Some(next_col) = try_match_candidate_at(
            line_bytes,
            line_num,
            col,
            &candidates[idx],
            min_col,
            results,
        ) {
            next_allowed[idx] = (line_num, next_col);
        }
    }
}

fn match_multi_bitmask(
    source_text: &str,
    candidates: &[PatternCandidate<'_>],
    results: &mut Vec<PatternMatch>,
) {
    let mut needle_bitmask = [0u64; 256];
    let mut min_pat_len = usize::MAX;
    for (idx, cand) in candidates.iter().enumerate() {
        needle_bitmask[cand.needle_byte as usize] |= 1u64 << idx;
        min_pat_len = min_pat_len.min(cand.min_len);
    }

    // Stores (last_matched_line_num, next_allowed_col) so no per-line fill(0) is required
    let mut next_allowed = vec![(0u32, 0usize); candidates.len()];

    for (line_idx, line) in source_text.lines().enumerate() {
        if line.len() < min_pat_len {
            continue;
        }
        let line_bytes = line.as_bytes();
        let line_num = (line_idx + 1) as u32;
        let mut col = 0;

        while col < line_bytes.len() {
            if has_bitmask_block_miss(line_bytes, col, &needle_bitmask) {
                col += 8;
                continue;
            }
            let bits = needle_bitmask[line_bytes[col] as usize];
            if bits != 0 {
                match_bitmask_column(
                    line_bytes,
                    line_num,
                    col,
                    bits,
                    candidates,
                    &mut next_allowed,
                    results,
                );
            }
            col += 1;
        }
    }
}

fn match_dense_column(
    line_bytes: &[u8],
    line_num: u32,
    col: usize,
    anchor: u8,
    candidates: &[PatternCandidate<'_>],
    next_allowed: &mut [usize],
    results: &mut Vec<PatternMatch>,
) {
    for (idx, cand) in candidates.iter().enumerate() {
        if cand.needle_byte != anchor {
            continue;
        }
        if let Some(next_col) =
            try_match_candidate_at(line_bytes, line_num, col, cand, next_allowed[idx], results)
        {
            next_allowed[idx] = next_col;
        }
    }
}

fn match_multi_dense(
    source_text: &str,
    candidates: &[PatternCandidate<'_>],
    results: &mut Vec<PatternMatch>,
) {
    let mut needle_mask = [false; 256];
    let mut min_pat_len = usize::MAX;
    for cand in candidates {
        needle_mask[cand.needle_byte as usize] = true;
        min_pat_len = min_pat_len.min(cand.min_len);
    }

    let mut next_allowed = vec![0usize; candidates.len()];

    for (line_idx, line) in source_text.lines().enumerate() {
        if line.len() < min_pat_len {
            continue;
        }
        let line_bytes = line.as_bytes();
        if !has_any_candidate_byte(line_bytes, &needle_mask) {
            continue;
        }
        let line_num = (line_idx + 1) as u32;
        next_allowed.fill(0);

        for (col, &b) in line_bytes.iter().enumerate() {
            if needle_mask[b as usize] {
                match_dense_column(
                    line_bytes,
                    line_num,
                    col,
                    b,
                    candidates,
                    &mut next_allowed,
                    results,
                );
            }
        }
    }
}

fn match_multi_patterns(source_text: &str, patterns: &[String], results: &mut Vec<PatternMatch>) {
    let candidates = build_pattern_candidates(patterns);
    if candidates.is_empty() {
        return;
    }
    if candidates.len() <= 64 {
        match_multi_bitmask(source_text, &candidates, results);
    } else {
        match_multi_dense(source_text, &candidates, results);
    }
}

/// 64-bit SWAR (SIMD Within A Register) fast newline detector.
/// Scans 8-byte words for 0x0A (\n) using bit-manipulation magic:
/// `has_zero_byte(w ^ 0x0A0A0A0A0A0A0A0A)`
#[inline(always)]
pub fn has_newline_swar(word: u64) -> bool {
    let xor = word ^ 0x0A0A0A0A0A0A0A0A;
    (xor.wrapping_sub(0x0101010101010101)) & (!xor) & 0x8080808080808080 != 0
}

#[inline]
fn collect_chunk_newlines(chunk: &[u8; 8], base_offset: usize, offsets: &mut Vec<usize>) {
    let word = u64::from_le_bytes(*chunk);
    if !has_newline_swar(word) {
        return;
    }
    for (lane, &byte_val) in chunk.iter().enumerate() {
        if byte_val == b'\n' {
            offsets.push(base_offset + lane);
        }
    }
}

/// Computes all newline byte offsets within a source buffer using 64-bit SWAR block skips.
pub fn find_newline_offsets(bytes: &[u8]) -> Vec<usize> {
    let mut offsets = Vec::new();
    let (chunks, remainder) = bytes.as_chunks::<8>();
    let mut base_offset = 0usize;
    for chunk in chunks {
        collect_chunk_newlines(chunk, base_offset, &mut offsets);
        base_offset += 8;
    }
    for (lane, &byte_val) in remainder.iter().enumerate() {
        if byte_val == b'\n' {
            offsets.push(base_offset + lane);
        }
    }
    offsets
}

#[inline]
fn count_chunk_newlines(chunk: &[u8; 8]) -> usize {
    let word = u64::from_le_bytes(*chunk);
    if !has_newline_swar(word) {
        return 0;
    }
    chunk.iter().filter(|&&byte_val| byte_val == b'\n').count()
}

/// Fast line counter using 64-bit SWAR skipping.
pub fn count_lines_swar(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let mut count = 1usize;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        count += count_chunk_newlines(chunk);
    }
    count += remainder
        .iter()
        .filter(|&&byte_val| byte_val == b'\n')
        .count();
    count
}

/// Calculates effective indentation level of a single source line (1 unit = 4 spaces or 1 tab).
pub fn measure_line_indent_level(line: &str) -> u32 {
    let mut spaces = 0;
    for b in line.bytes() {
        if b == b' ' {
            spaces += 1;
        } else if b == b'\t' {
            spaces += 4;
        } else {
            break;
        }
    }
    spaces / 4
}

/// Detailed count of curly brace delimiters in a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BraceBalance {
    pub opens: u32,
    pub closes: u32,
    pub delta: i32,
}

/// Counts curly braces with detailed opens, closes, and net delta (opens - closes).
pub fn count_braces_detailed(line: &str) -> BraceBalance {
    let mut opens = 0u32;
    let mut closes = 0u32;
    for &b in line.as_bytes() {
        opens += u32::from(b == b'{');
        closes += u32::from(b == b'}');
    }
    BraceBalance {
        opens,
        closes,
        delta: (opens as i32) - (closes as i32),
    }
}

/// Counts net change in curly brace depth within a text line (opens - closes).
pub fn count_brace_delta(line: &str) -> i32 {
    count_braces_detailed(line).delta
}

const ZERO_BUMPY_ROAD: BumpyRoadResult = BumpyRoadResult {
    bumpy_score: 0.0,
    is_bumpy: false,
    mean_depth: 0.0,
    variance_depth: 0.0,
    spikes_count: 0,
};

fn compute_indent_baseline(slice: &[String]) -> (usize, i32, i64) {
    let mut non_blank_count = 0usize;
    let mut depth_sum = 0i64;
    let mut base_indent: Option<i32> = None;

    for line in slice {
        if line.trim().is_empty() {
            continue;
        }
        let depth = measure_line_indent_level(line) as i32;
        let base = *base_indent.get_or_insert(depth);
        let rel_depth = (depth - base).max(0);
        depth_sum += rel_depth as i64;
        non_blank_count += 1;
    }

    (non_blank_count, base_indent.unwrap_or(0), depth_sum)
}

fn compute_indent_variance(slice: &[String], base: i32, mean_depth: f64) -> (f64, u32) {
    let mut variance_sum = 0.0f64;
    let mut spikes_count = 0u32;
    let mut prev_depth = 0i32;

    for line in slice {
        if line.trim().is_empty() {
            continue;
        }
        let rel_depth = (measure_line_indent_level(line) as i32 - base).max(0);
        let diff = (rel_depth as f64) - mean_depth;
        variance_sum += diff * diff;
        if (rel_depth - prev_depth).abs() >= 2 {
            spikes_count += 1;
        }
        prev_depth = rel_depth;
    }

    (variance_sum, spikes_count)
}

/// Evaluates Bumpy Road structural irregularity and spatial depth variance across a line span.
pub fn evaluate_bumpy_road(lines: &[String], start_line: u32, end_line: u32) -> BumpyRoadResult {
    const MIN_BUMPY_LINE_SPAN: usize = 20;
    const MIN_BUMPY_SCORE_THRESHOLD: f64 = 12.0;

    let total_lines = end_line
        .checked_sub(start_line)
        .map_or(0, |d| d as usize + 1);
    if lines.is_empty()
        || total_lines < MIN_BUMPY_LINE_SPAN
        || start_line < 1
        || (end_line as usize) > lines.len()
    {
        return ZERO_BUMPY_ROAD;
    }

    let slice = &lines[(start_line - 1) as usize..=(end_line - 1) as usize];
    let (non_blank_count, base, depth_sum) = compute_indent_baseline(slice);
    if non_blank_count < MIN_BUMPY_LINE_SPAN {
        return ZERO_BUMPY_ROAD;
    }

    let mean_depth = (depth_sum as f64) / (non_blank_count as f64);
    let (variance_sum, spikes_count) = compute_indent_variance(slice, base, mean_depth);

    let variance_depth = ((variance_sum / (non_blank_count as f64)) * 100.0).round() / 100.0;
    let mean_depth_rounded = (mean_depth * 100.0).round() / 100.0;
    let raw_score = (spikes_count as f64) * variance_depth * mean_depth.max(1.0);
    let bumpy_score = ((raw_score.min(100.0)) * 10.0).round() / 10.0;
    let is_bumpy = bumpy_score >= MIN_BUMPY_SCORE_THRESHOLD && spikes_count >= 3;

    BumpyRoadResult {
        bumpy_score,
        is_bumpy,
        mean_depth: mean_depth_rounded,
        variance_depth,
        spikes_count,
    }
}

/// Fast vectorized batch probe testing multiple trigger groups against target content.
///
/// Builds a single 256-byte presence table over `content` once, then rejects triggers
/// whose bytes are absent in O(|trigger|) before calling `content.contains`.
/// Empty trigger groups return true (safe fallback contract).
/// Empty content returns false when groups have non-empty triggers.
pub fn batch_probe_triggers(content: &str, trigger_groups: &[Vec<String>]) -> Vec<bool> {
    if content.is_empty() {
        return trigger_groups.iter().map(|g| g.is_empty()).collect();
    }

    let content_bytes = content.as_bytes();
    let mut content_present = [false; 256];
    let mut i = 0;
    while i + 8 <= content_bytes.len() {
        content_present[content_bytes[i] as usize] = true;
        content_present[content_bytes[i + 1] as usize] = true;
        content_present[content_bytes[i + 2] as usize] = true;
        content_present[content_bytes[i + 3] as usize] = true;
        content_present[content_bytes[i + 4] as usize] = true;
        content_present[content_bytes[i + 5] as usize] = true;
        content_present[content_bytes[i + 6] as usize] = true;
        content_present[content_bytes[i + 7] as usize] = true;
        i += 8;
    }
    while i < content_bytes.len() {
        content_present[content_bytes[i] as usize] = true;
        i += 1;
    }

    let mut results = Vec::with_capacity(trigger_groups.len());

    for group in trigger_groups {
        if group.is_empty() {
            results.push(true);
            continue;
        }

        let mut has_valid_trigger = false;
        let mut matched = false;
        for trigger in group {
            let t_bytes = trigger.as_bytes();
            if t_bytes.is_empty() {
                continue;
            }
            has_valid_trigger = true;
            if t_bytes.iter().all(|&b| content_present[b as usize])
                && content.contains(trigger.as_str())
            {
                matched = true;
                break;
            }
        }

        results.push(if !has_valid_trigger { true } else { matched });
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pattern_match() {
        let text = "const foo = 1;\nconst bar = foo + 1;";
        let matches = run_fast_pattern_match(text, &["foo".to_string()]);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].line, 1);
        assert_eq!(matches[0].column, 7);
        assert_eq!(matches[1].line, 2);
        assert_eq!(matches[1].column, 13);
    }

    #[test]
    fn test_empty_inputs() {
        assert!(run_fast_pattern_match("", &["foo".to_string()]).is_empty());
        assert!(run_fast_pattern_match("const x = 1;", &[]).is_empty());
        assert!(run_fast_pattern_match("const x = 1;", &["".to_string()]).is_empty());
    }

    #[test]
    fn test_multiple_patterns_same_line() {
        let text = "const foo = bar + baz;";
        let matches = run_fast_pattern_match(
            text,
            &["foo".to_string(), "bar".to_string(), "baz".to_string()],
        );
        assert_eq!(matches.len(), 3);
        assert!(matches.iter().any(|m| m.pattern == "foo" && m.column == 7));
        assert!(matches.iter().any(|m| m.pattern == "bar" && m.column == 13));
        assert!(matches.iter().any(|m| m.pattern == "baz" && m.column == 19));
    }

    #[test]
    fn test_unicode_and_cjk_match() {
        let text = "let 用户名 = \"管理员\"; // 用户名校验";
        let matches = run_fast_pattern_match(text, &["用户名".to_string(), "管理员".to_string()]);
        assert_eq!(matches.len(), 3);
    }

    #[test]
    fn test_repeated_matches_in_single_line() {
        let text = "aaa bbb aaa ccc aaa";
        let matches = run_fast_pattern_match(text, &["aaa".to_string()]);
        assert_eq!(matches.len(), 3);
        assert_eq!(matches[0].column, 1);
        assert_eq!(matches[1].column, 9);
        assert_eq!(matches[2].column, 17);
    }

    #[test]
    fn test_no_matches() {
        let text = "function calculate() { return 42; }";
        let matches = run_fast_pattern_match(text, &["eval".to_string(), "exec".to_string()]);
        assert!(matches.is_empty());
    }

    #[test]
    fn test_pattern_longer_than_line_and_newlines() {
        let text = "short\nline\n";
        let matches = run_fast_pattern_match(
            text,
            &[
                "this_pattern_is_longer_than_line".to_string(),
                "short".to_string(),
            ],
        );
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].line, 1);
        assert_eq!(matches[0].match_text, "short");
    }

    #[test]
    fn test_swar_newline_indexing() {
        let text = "alpha\nbeta\r\ngamma\ndelta";
        let offsets = find_newline_offsets(text.as_bytes());
        assert_eq!(offsets, vec![5, 11, 17]);

        let line_count = count_lines_swar(text.as_bytes());
        assert_eq!(line_count, 4);

        let empty_offsets = find_newline_offsets(b"");
        assert!(empty_offsets.is_empty());
        assert_eq!(count_lines_swar(b""), 0);

        let single_line = b"single line without newline";
        assert!(find_newline_offsets(single_line).is_empty());
        assert_eq!(count_lines_swar(single_line), 1);
    }

    #[test]
    fn test_indent_level_and_bumpy_road() {
        assert_eq!(measure_line_indent_level("no indent"), 0);
        assert_eq!(measure_line_indent_level("    four spaces"), 1);
        assert_eq!(measure_line_indent_level("        eight spaces"), 2);
        assert_eq!(measure_line_indent_level("\tone tab"), 1);
        assert_eq!(measure_line_indent_level("\t    tab plus four spaces"), 2);

        // Under 20 lines -> empty result
        let short_lines: Vec<String> = (0..10).map(|i| format!("line {}", i)).collect();
        let short_res = evaluate_bumpy_road(&short_lines, 1, 10);
        assert_eq!(short_res.bumpy_score, 0.0);
        assert!(!short_res.is_bumpy);

        // 25 alternating lines (jumping by depth 2 every other line)
        let mut bumpy_lines = Vec::new();
        for i in 0..25 {
            if i % 2 == 0 {
                bumpy_lines.push("    even line".to_string());
            } else {
                bumpy_lines.push("            odd line deeply indented".to_string());
            }
        }
        let bumpy_res = evaluate_bumpy_road(&bumpy_lines, 1, 25);
        assert!(bumpy_res.spikes_count >= 10);
        assert!(bumpy_res.variance_depth > 0.0);
        assert!(bumpy_res.is_bumpy);
        assert!(bumpy_res.bumpy_score >= 12.0);
    }

    #[test]
    fn test_batch_probe_triggers() {
        let content = concat!(
            "function processData(items) {\n",
            "    for (const item of items) {\n",
            "        console.log(item);\n",
            "    }\n",
            "}"
        );
        let groups = vec![
            vec!["for".to_string(), "while".to_string()], // loops: matches
            vec!["password".to_string(), "api_key".to_string()], // secrets: no match
            vec!["class".to_string(), "interface".to_string()], // class: no match
            vec!["console".to_string()],                  // console: matches
            vec![], // empty group: matches (safe fallback contract)
        ];

        let results = batch_probe_triggers(content, &groups);
        assert_eq!(results, vec![true, false, false, true, true]);

        let empty_results = batch_probe_triggers("", &groups);
        assert_eq!(empty_results, vec![false, false, false, false, true]);
    }

    #[test]
    fn test_brace_balance() {
        let line = "function test() { if (true) { doSomething(); } }";
        let balance = count_braces_detailed(line);
        assert_eq!(balance.opens, 2);
        assert_eq!(balance.closes, 2);
        assert_eq!(balance.delta, 0);

        let unclosed = "class Foo {";
        assert_eq!(count_brace_delta(unclosed), 1);

        let closing = "}";
        assert_eq!(count_brace_delta(closing), -1);
    }

    #[test]
    fn test_large_multi_pattern_teddy_parity() {
        let padding = "const fillerValue = 1234567890;\n".repeat(30);
        let text = format!("{padding}let targetAlpha = 1;\n{padding}let targetBeta = 2;\n");
        let mut patterns: Vec<String> = (0..24).map(|i| format!("unusedPattern_{i:02}")).collect();
        patterns.push("targetAlpha".to_string());
        patterns.push("targetBeta".to_string());

        assert!(has_any_pattern(&text, &patterns));
        assert!(!has_any_pattern(&text, &patterns[..24]));

        let matches = run_fast_pattern_match(&text, &patterns);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].pattern, "targetAlpha");
        assert_eq!(matches[0].line, 31);
        assert_eq!(matches[1].pattern, "targetBeta");
        assert_eq!(matches[1].line, 62);
    }
}
