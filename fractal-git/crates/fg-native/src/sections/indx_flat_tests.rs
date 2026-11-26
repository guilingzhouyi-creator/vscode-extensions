use fg_core::models::{FileMode, IndexStage, Oid};

use super::FlatIndxView;
use crate::codec::FieldWriter;
use crate::error::NativeError;
use crate::sections::indx::{FLAG_ASSUME_VALID, FLAG_INTENT_TO_ADD, FLAG_SKIP_WORKTREE, STAT_LEN};
use crate::sections::{IndexEntry, IndxSection, StatCache};

fn build_oid(seed: u16) -> Oid {
    let mut raw = [0u8; 20];
    let hi = (seed >> 8) as u8;
    let lo = (seed & 0xFF) as u8;
    raw[0] = lo;
    raw[1] = hi;
    raw[19] = lo.wrapping_mul(7).wrapping_add(hi);
    Oid::from_bytes(raw)
}

fn build_large_index(count: usize) -> IndxSection {
    let modes = [
        FileMode::RegularFile,
        FileMode::ExecutableFile,
        FileMode::Symlink,
        FileMode::Gitlink,
        FileMode::Directory,
    ];
    let stages = [
        IndexStage::Normal,
        IndexStage::Base,
        IndexStage::Ours,
        IndexStage::Theirs,
    ];
    let flag_combos = [
        0,
        FLAG_ASSUME_VALID,
        FLAG_SKIP_WORKTREE,
        FLAG_INTENT_TO_ADD,
        FLAG_ASSUME_VALID | FLAG_SKIP_WORKTREE,
    ];
    let mut entries = Vec::with_capacity(count);
    for idx in 0..count {
        let mode = modes[idx % modes.len()];
        let stage = stages[(idx / 5) % stages.len()];
        let flags = flag_combos[(idx / 7) % flag_combos.len()];
        let path = if mode.is_tree() && idx % 2 == 0 {
            format!("dir_{:04}/sub/", idx)
        } else {
            format!("dir_{:02}/file_{:04}.rs", idx % 17, idx)
        };
        let mut entry = IndexEntry::new(path, mode, build_oid(idx as u16));
        entry.stage = stage;
        entry.flags = flags;
        entry.stat = StatCache {
            mtime_secs: 1_700_000_000 + idx as i64,
            mtime_nanos: (idx as u32) * 1_000 + 7,
            ctime_secs: -100 + idx as i64,
            ctime_nanos: (idx as u32) * 500 + 3,
            size: (5_000_000_000u64).wrapping_add(idx as u64 * 4096),
            dev: 0xDEAD_0000 + idx as u64,
            ino: 0x1_0000_0000_0000 + idx as u64,
            uid: 1000 + (idx as u32 % 16),
            gid: 2000 + (idx as u32 % 8),
        };
        entries.push(entry);
    }
    IndxSection::from_entries(entries).expect("from_entries must succeed")
}

#[test]
fn round_trip_500_entries_matches_decoded_index_field_by_field() {
    let original = build_large_index(500);
    let payload = original.encode().expect("encode 500 entries");
    let decoded = IndxSection::decode(&payload).expect("decode 500 entries");
    let flat = FlatIndxView::parse(&payload).expect("flat parse 500 entries");

    assert_eq!(flat.len(), decoded.len());
    assert!(!flat.is_empty());

    let expected_entries = decoded.entries();
    assert_eq!(flat.iter().len(), expected_entries.len());

    for (idx, (flat_entry, owned_entry)) in flat.iter().zip(expected_entries.iter()).enumerate() {
        assert_eq!(flat_entry.path, owned_entry.path.as_str());
        assert_eq!(flat_entry.mode, owned_entry.mode);
        assert_eq!(Some(flat_entry.oid), owned_entry.oid.as_sha1_bytes());
        assert_eq!(flat_entry.stage, owned_entry.stage);
        assert_eq!(flat_entry.flags, owned_entry.flags);
        assert_eq!(flat_entry.stat, owned_entry.stat);
        assert!(flat_entry.stat.size > u32::MAX as u64);
        assert_eq!(
            flat_entry.is_assume_valid(),
            owned_entry.flags & FLAG_ASSUME_VALID != 0
        );
        assert_eq!(
            flat_entry.is_skip_worktree(),
            owned_entry.flags & FLAG_SKIP_WORKTREE != 0
        );
        assert_eq!(
            flat_entry.is_intent_to_add(),
            owned_entry.flags & FLAG_INTENT_TO_ADD != 0
        );

        assert_eq!(flat.get(idx), Some(flat_entry));
    }
    assert!(flat.get(flat.len()).is_none());
}

#[test]
fn find_by_path_handles_hits_stages_and_misses() {
    let original = build_large_index(500);
    let payload = original.encode().expect("encode");
    let decoded = IndxSection::decode(&payload).expect("decode");
    let flat = FlatIndxView::parse(&payload).expect("flat parse");

    for sample_idx in [0usize, 1, 123, 250, 498, 499] {
        let target = &decoded.entries()[sample_idx];
        let found = flat
            .find_by_path(target.path.as_str(), target.stage)
            .expect("existing entry must be found");
        assert_eq!(found.path, target.path.as_str());
        assert_eq!(found.stage, target.stage);
        assert_eq!(Some(found.oid), target.oid.as_sha1_bytes());
    }

    assert!(flat
        .find_by_path("nonexistent/path.rs", IndexStage::Normal)
        .is_none());
    let first = &decoded.entries()[0];
    let wrong_stage = if first.stage == IndexStage::Normal {
        IndexStage::Theirs
    } else {
        IndexStage::Normal
    };
    assert!(flat
        .find_by_path(first.path.as_str(), wrong_stage)
        .is_none());
}

#[test]
fn empty_index_parses_cleanly() {
    let empty = IndxSection::new().encode().expect("encode empty");
    let flat = FlatIndxView::parse(&empty).expect("parse empty");
    assert!(flat.is_empty());
    assert_eq!(flat.len(), 0);
    assert!(flat.get(0).is_none());
    assert!(flat.find_by_path("any.txt", IndexStage::Normal).is_none());
    assert_eq!(flat.iter().count(), 0);
}

#[test]
fn rejects_truncated_and_corrupt_payloads() {
    assert!(matches!(
        FlatIndxView::parse(&[0x01, 0x00]),
        Err(NativeError::FieldOverrun {
            field: "index_count",
            ..
        })
    ));

    let original = build_large_index(8);
    let encoded = original.encode().expect("encode");

    let truncated = &encoded[..encoded.len() - 5];
    assert!(matches!(
        FlatIndxView::parse(truncated),
        Err(NativeError::FieldOverrun { .. })
    ));

    let mut trailing = encoded.clone();
    trailing.push(0xAA);
    assert!(matches!(
        FlatIndxView::parse(&trailing),
        Err(NativeError::TruncatedRecord {
            tag: "INDX",
            remaining: 1
        })
    ));
}

#[test]
fn rejects_unsorted_and_unsafe_paths() {
    let mut writer = FieldWriter::new();
    writer.write_u32(2);
    for path in ["z.txt", "a.txt"] {
        writer.write_string("entry_path", path).expect("write");
        writer.write_u32(FileMode::RegularFile.to_u32());
        writer.write_oid(&build_oid(1)).expect("oid");
        writer.write_u8(0);
        writer.write_u8(0);
        writer.extend_zeros(STAT_LEN);
    }
    let unsorted = writer.finish();
    assert!(matches!(
        FlatIndxView::parse(&unsorted),
        Err(NativeError::IndexOutOfOrder { position: 1 })
    ));

    let mut bad_writer = FieldWriter::new();
    bad_writer.write_u32(1);
    bad_writer
        .write_string("entry_path", "../escape.txt")
        .expect("write");
    bad_writer.write_u32(FileMode::RegularFile.to_u32());
    bad_writer.write_oid(&build_oid(2)).expect("oid");
    bad_writer.write_u8(0);
    bad_writer.write_u8(0);
    bad_writer.extend_zeros(STAT_LEN);
    let bad_path = bad_writer.finish();
    assert!(matches!(
        FlatIndxView::parse(&bad_path),
        Err(NativeError::InvalidPath { .. })
    ));
}
