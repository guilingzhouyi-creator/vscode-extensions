//! Deterministic shrinking property-based verification across core Taxis kernel invariants
//! (`AdvancedDiffEngine`, `FastCdcChunker` vs `StreamingFastCdc`, `InMemoryIndexTree` vs `BTreeMap`).

use std::collections::BTreeMap;

use fg_algorithms::cdc::{FastCdcChunker, StreamingFastCdc};
use fg_algorithms::diff::{
    verify_offset_edits, AdvancedDiffEngine, AdvancedDiffOptions, OffsetEdit,
};
use fg_core::models::{FileMode, IndexStage, Oid};
use fg_index::InMemoryIndexTree;

struct PropRng(u64);

impl PropRng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0xA076_1D64_78BD_642F)
    }

    fn next(&mut self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        self.0 = z ^ (z >> 31);
        self.0
    }

    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            return 0;
        }
        (self.next() as usize) % upper
    }
}

fn generate_text(rng: &mut PropRng, lines: usize) -> String {
    const TOKENS: &[&str] = &[
        "fn alpha(x: u32) -> u32 {\n",
        "    let sum = x.wrapping_add(1);\n",
        "    if sum > 42 { return sum; }\n",
        "    // unicode: 核心算法 δ\n",
        "}\n",
        "pub struct Node { pub id: u64 }\n",
    ];
    let mut out = String::with_capacity(lines * 28);
    for _ in 0..lines {
        out.push_str(TOKENS[rng.range(TOKENS.len())]);
    }
    out
}

#[test]
fn property_advanced_diff_offset_edits_reconstruct_new_text() {
    let mut rng = PropRng::new(0xD1FF_9001);
    let opts = AdvancedDiffOptions::default();

    for case in 0..256 {
        let old_lines = rng.range(160);
        let new_lines = rng.range(160);
        let old_text = generate_text(&mut rng, old_lines);
        let new_text = generate_text(&mut rng, new_lines);
        let res = AdvancedDiffEngine::diff(&old_text, &new_text, &opts);
        let flat_edits: Vec<OffsetEdit> = res.line_edits.iter().map(|le| le.old_bytes).collect();
        assert!(
            verify_offset_edits(old_text.as_bytes(), new_text.as_bytes(), &flat_edits),
            "line_edits failed byte reconstruction on case {case}"
        );
        for line_edit in &res.line_edits {
            if !line_edit.inline_edits.is_empty() {
                let single_old = &old_text
                    [line_edit.old_bytes.old_start as usize..line_edit.old_bytes.old_end as usize];
                let single_new = &new_text
                    [line_edit.old_bytes.new_start as usize..line_edit.old_bytes.new_end as usize];
                let rel_inline: Vec<OffsetEdit> = line_edit
                    .inline_edits
                    .iter()
                    .map(|e| OffsetEdit {
                        old_start: e.old_start - line_edit.old_bytes.old_start,
                        old_end: e.old_end - line_edit.old_bytes.old_start,
                        new_start: e.new_start - line_edit.old_bytes.new_start,
                        new_end: e.new_end - line_edit.old_bytes.new_start,
                    })
                    .collect();
                assert!(
                    verify_offset_edits(single_old.as_bytes(), single_new.as_bytes(), &rel_inline),
                    "inline_edits failed reconstruction on case {case}"
                );
            }
        }
    }
}

struct FragmentedReader<'a> {
    data: &'a [u8],
    pos: usize,
    step: usize,
}

impl std::io::Read for FragmentedReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.data.len() {
            return Ok(0);
        }
        let take = self.step.min(buf.len()).min(self.data.len() - self.pos);
        buf[..take].copy_from_slice(&self.data[self.pos..self.pos + take]);
        self.pos += take;
        Ok(take)
    }
}

#[test]
fn property_streaming_fast_cdc_matches_oneshot_across_arbitrary_feeds() {
    let mut rng = PropRng::new(0xCDC0_57EA);
    let chunker = FastCdcChunker::new(1024, 4096, 16384);

    for case in 0..128usize {
        let len = (rng.range(48 * 1024)).max(1);
        let mut payload = vec![0u8; len];
        for b in &mut payload {
            *b = (rng.next() & 0xFF) as u8;
        }
        let expected: Vec<(usize, usize)> = chunker.iter_boundaries(&payload).collect();

        let step = (rng.range(5120) + 1).min(payload.len());
        let mut streaming = StreamingFastCdc::with_chunker(
            FragmentedReader {
                data: &payload,
                pos: 0,
                step,
            },
            chunker.clone(),
        );
        let mut actual = Vec::new();
        while let Some(desc) = streaming.next_chunk().expect("stream chunk") {
            actual.push((desc.offset, desc.length));
        }
        assert_eq!(actual, expected, "streaming CDC divergence on case {case}");
    }
}

#[derive(Clone, Copy)]
enum IndexOp {
    Stage(u16, u64, bool),
    Remove(u16),
    Conflict(u16, u64, u8),
}

fn key_for(key_id: u16) -> String {
    if key_id.is_multiple_of(4) {
        format!("k{key_id:03}")
    } else {
        format!("dir_{}/nested/entry_{key_id:03}.rs", key_id % 9)
    }
}

fn run_index_sequence(ops: &[IndexOp]) -> Result<(), String> {
    let mut tree = InMemoryIndexTree::new();
    let mut ref_entries: BTreeMap<String, (FileMode, Oid, bool)> = BTreeMap::new();
    let mut ref_conflicts: BTreeMap<String, [Option<Oid>; 3]> = BTreeMap::new();

    for &op in ops {
        match op {
            IndexOp::Stage(key_id, oid_seed, is_sparse) => {
                let mut raw = [0u8; 20];
                raw[..8].copy_from_slice(&oid_seed.to_le_bytes());
                let oid = Oid::from_bytes(raw);
                let key = key_for(key_id);
                if is_sparse {
                    tree.stage_sparse_directory(&key, oid)
                        .map_err(|e| e.to_string())?;
                    ref_conflicts.remove(&key);
                    ref_entries.insert(key, (FileMode::Directory, oid, true));
                } else {
                    tree.stage_oid(&key, FileMode::RegularFile, oid)
                        .map_err(|e| e.to_string())?;
                    ref_conflicts.remove(&key);
                    ref_entries.insert(key, (FileMode::RegularFile, oid, false));
                }
            }
            IndexOp::Remove(key_id) => {
                let key = key_for(key_id);
                let got = tree.remove_file(&key);
                let exp = ref_entries.remove(&key).is_some() | ref_conflicts.remove(&key).is_some();
                if got != exp {
                    return Err(format!("remove mismatch for {key}: got={got}, exp={exp}"));
                }
            }
            IndexOp::Conflict(key_id, oid_seed, stage_slot) => {
                let mut raw = [0u8; 20];
                raw[..8].copy_from_slice(&oid_seed.to_le_bytes());
                let oid = Oid::from_bytes(raw);
                let key = key_for(key_id);
                let (stage, slot_idx) = match stage_slot % 3 {
                    0 => (IndexStage::Base, 0),
                    1 => (IndexStage::Ours, 1),
                    _ => (IndexStage::Theirs, 2),
                };
                tree.stage_conflict(&key, FileMode::RegularFile, oid, stage)
                    .map_err(|e| e.to_string())?;
                ref_conflicts.entry(key).or_insert([None, None, None])[slot_idx] = Some(oid);
            }
        }
    }

    if tree.entry_count() != ref_entries.len() {
        return Err(format!(
            "entry_count mismatch: {} != {}",
            tree.entry_count(),
            ref_entries.len()
        ));
    }
    if tree.conflict_count() != ref_conflicts.len() {
        return Err(format!(
            "conflict_count mismatch: {} != {}",
            tree.conflict_count(),
            ref_conflicts.len()
        ));
    }
    for (actual, (exp_key, (exp_mode, exp_oid, exp_sparse))) in
        tree.iter_entries().zip(ref_entries.iter())
    {
        if actual.path_key != exp_key.as_str()
            || actual.mode != *exp_mode
            || actual.oid != *exp_oid
            || actual.is_sparse_dir != *exp_sparse
        {
            return Err(format!("entry mismatch at {exp_key}"));
        }
    }
    if ref_conflicts.is_empty() {
        let oid_a = tree
            .write_tree_with_persister(|_| Ok(()))
            .map_err(|e| e.to_string())?;
        let oid_b = tree
            .write_tree_with_payload_persister(|p| {
                Ok(fg_core::models::compute_object_oid(
                    fg_core::models::ObjectKind::Tree,
                    p,
                ))
            })
            .map_err(|e| e.to_string())?;
        if oid_a != oid_b {
            return Err("tree persister vs payload persister OID mismatch".to_owned());
        }
    }
    Ok(())
}

#[test]
fn property_dense_index_tree_matches_reference_with_shrinking() {
    let mut rng = PropRng::new(0x1ADE_C50A);
    for case in 0..160usize {
        let op_count = (rng.range(320)).max(8);
        let mut ops = Vec::with_capacity(op_count);
        for step in 0..op_count {
            let key_id = rng.range(180) as u16;
            let op = match rng.range(6) {
                0 => IndexOp::Remove(key_id),
                1 if step.is_multiple_of(7) => {
                    IndexOp::Conflict(key_id, rng.next(), rng.range(3) as u8)
                }
                _ => IndexOp::Stage(key_id, rng.next(), key_id.is_multiple_of(19)),
            };
            ops.push(op);
        }
        if let Err(err) = run_index_sequence(&ops) {
            // Deterministic delta-shrinking to report minimal failing operation sequence.
            let mut minimal = ops;
            let mut idx = 0usize;
            while idx < minimal.len() && minimal.len() > 1 {
                let mut candidate = minimal.clone();
                candidate.remove(idx);
                if run_index_sequence(&candidate).is_err() {
                    minimal = candidate;
                } else {
                    idx += 1;
                }
            }
            panic!(
                "case {case} failed (shrunk from {op_count} to {} ops): {err}",
                minimal.len()
            );
        }
    }
}
