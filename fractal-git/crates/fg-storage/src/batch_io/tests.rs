use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use super::{BatchFileIo, ReadRange};

fn scratch_file(label: &str, data: &[u8]) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("fg_batch_io_{label}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("pack.bin");
    std::fs::write(&path, data).expect("write fixture");
    (dir, path)
}

#[test]
fn batch_file_io_matches_sequential_seek_read_across_waves() {
    let payload: Vec<u8> = (0..131_072usize)
        .map(|i| ((i.wrapping_mul(37)) ^ (i >> 7)) as u8)
        .collect();
    let (dir, path) = scratch_file("parity", &payload);

    let reader = BatchFileIo::open(&path).expect("open batch io");
    assert_eq!(reader.total_len(), payload.len() as u64);
    assert!(reader.read_ranges_batch(&[]).expect("empty").is_empty());

    // 140 ranges spanning multiple MAX_IN_FLIGHT=64 waves, overlaps, zero-len, and EOF boundary.
    let mut ranges = Vec::with_capacity(140);
    for i in 0..138u64 {
        let off = (i * 7919) % 120_000;
        let len = if i % 19 == 0 {
            0
        } else {
            ((i * 257) % 4096 + 1) as usize
        };
        ranges.push(ReadRange { offset: off, len });
    }
    ranges.push(ReadRange {
        offset: (payload.len() - 17) as u64,
        len: 17,
    });
    ranges.push(ReadRange {
        offset: 0,
        len: 8192,
    });

    let batch_out = reader.read_ranges_batch(&ranges).expect("read batch");
    assert_eq!(batch_out.len(), ranges.len());

    let mut seq_file = File::open(&path).expect("open seq");
    for (idx, r) in ranges.iter().enumerate() {
        let mut expected = vec![0u8; r.len];
        seq_file.seek(SeekFrom::Start(r.offset)).expect("seek");
        seq_file.read_exact(&mut expected).expect("read_exact");
        assert_eq!(
            batch_out[idx], expected,
            "BatchFileIo mismatch at range #{idx} ({r:?})"
        );
    }

    // Out-of-bounds read fails closed without leaking handles or hanging.
    let oob = reader.read_ranges_batch(&[ReadRange {
        offset: payload.len() as u64 - 4,
        len: 16,
    }]);
    assert!(oob.is_err());

    let _ = std::fs::remove_dir_all(&dir);
}
