//! Module: fg-storage::materialized_cache::fs_ops — Volume Anchor & CAS Filesystem Primitives
//! File Path: crates/fg-storage/src/materialized_cache/fs_ops.rs
//! Architecture Role: Implements zero-`unsafe` same-volume detection, atomic CAS shard writes,
//!   isolated CoW/Ghost projection, and shard cleanup for [`super::MaterializedBlobPool`].

use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use fg_core::models::Oid;

use super::{CachePruneReport, MaterializeOutcome, MaterializeTargetKind};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum VolumeAnchor {
    #[cfg(windows)]
    Prefix(String),
    #[cfg(unix)]
    Dev(u64),
    #[cfg(not(any(windows, unix)))]
    Unsupported,
}

pub(super) fn volume_anchor(path: &Path) -> Option<VolumeAnchor> {
    #[cfg(windows)]
    {
        use std::path::Component;
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().ok()?.join(path)
        };
        if let Some(Component::Prefix(prefix)) = abs.components().next() {
            let norm = prefix
                .as_os_str()
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_ascii_uppercase();
            return Some(VolumeAnchor::Prefix(norm));
        }
        None
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mut cur = Some(path);
        while let Some(candidate) = cur {
            if let Ok(meta) = fs::metadata(candidate) {
                return Some(VolumeAnchor::Dev(meta.dev()));
            }
            cur = candidate.parent();
        }
        None
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        Some(VolumeAnchor::Unsupported)
    }
}

/// Reports whether `a` and `b` reside on the same filesystem/volume (zero `unsafe`).
#[must_use]
pub fn same_volume(a: &Path, b: &Path) -> bool {
    matches!((volume_anchor(a), volume_anchor(b)), (Some(va), Some(vb)) if va == vb)
}

pub(super) fn encode_oid_hex(oid: &Oid, out: &mut [u8; 40]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (i, &b) in oid.as_bytes().iter().enumerate() {
        out[i * 2] = HEX[(b >> 4) as usize];
        out[i * 2 + 1] = HEX[(b & 0x0f) as usize];
    }
}

pub(super) fn project_cached_file(
    cached: &Path,
    dst: &Path,
    kind: MaterializeTargetKind,
    same_vol: bool,
) -> Option<MaterializeOutcome> {
    match kind {
        MaterializeTargetKind::ReadOnlyGhost => {
            if same_vol {
                match crate::reflink::clone_file_cow_in_prepared_dir(cached, dst) {
                    Ok(crate::reflink::ReflinkKind::BlockCloned) => {
                        Some(MaterializeOutcome::HitReflink)
                    }
                    Ok(crate::reflink::ReflinkKind::GhostHardlink) => {
                        Some(MaterializeOutcome::HitHardlink)
                    }
                    Ok(crate::reflink::ReflinkKind::DeepCopied) => {
                        let _ = crate::reflink::set_readonly(dst, true);
                        Some(MaterializeOutcome::HitCopy)
                    }
                    Err(_) => None,
                }
            } else {
                fs::copy(cached, dst).ok()?;
                let _ = crate::reflink::set_readonly(dst, true);
                Some(MaterializeOutcome::HitCopy)
            }
        }
        MaterializeTargetKind::WritableInScope => {
            if same_vol {
                match crate::reflink::clone_file_writable_in_prepared_dir(cached, dst) {
                    Ok(crate::reflink::ReflinkKind::BlockCloned) => {
                        Some(MaterializeOutcome::HitReflink)
                    }
                    Ok(_) => Some(MaterializeOutcome::HitCopy),
                    Err(_) => None,
                }
            } else {
                fs::copy(cached, dst).ok()?;
                let _ = clear_readonly_if_needed(dst);
                Some(MaterializeOutcome::HitCopy)
            }
        }
    }
}

pub(super) fn try_populate_cas_file(cached_path: &Path, payload: &[u8]) -> io::Result<()> {
    if let Some(parent) = cached_path.parent() {
        if !parent.is_dir() {
            fs::create_dir_all(parent)?;
        }
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.tmp.{}.{}",
        cached_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("blob"),
        std::process::id(),
        seq
    );
    let tmp_path = cached_path.with_file_name(tmp_name);
    fs::write(&tmp_path, payload)?;
    let _ = crate::reflink::set_readonly(&tmp_path, true);
    if let Err(err) = fs::rename(&tmp_path, cached_path) {
        let _ = clear_readonly_if_needed(&tmp_path);
        let _ = fs::remove_file(&tmp_path);
        if !cached_path.is_file() {
            return Err(err);
        }
    }
    Ok(())
}

pub(super) fn write_target_direct(
    dst: &Path,
    payload: &[u8],
    kind: MaterializeTargetKind,
) -> io::Result<()> {
    fs::write(dst, payload)?;
    if kind == MaterializeTargetKind::ReadOnlyGhost {
        let _ = crate::reflink::set_readonly(dst, true);
    }
    Ok(())
}

pub(super) fn clear_readonly_if_needed(path: &Path) -> io::Result<()> {
    let meta = fs::metadata(path)?;
    let mut perms = meta.permissions();
    if perms.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(path, perms)?;
    }
    Ok(())
}

pub(super) fn count_tmp_files(root: &Path) -> usize {
    let mut count = 0usize;
    let Ok(shards) = fs::read_dir(root) else {
        return 0;
    };
    for shard in shards.flatten() {
        let path = shard.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(items) = fs::read_dir(&path) else {
            continue;
        };
        for entry in items.flatten() {
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.contains(".tmp."))
            {
                count += 1;
            }
        }
    }
    count
}

pub(super) fn prune_cache_shards(cache_root: &Path) -> io::Result<CachePruneReport> {
    let (mut removed, mut reclaimed) = (0usize, 0u64);
    for shard_entry in fs::read_dir(cache_root)? {
        let shard = shard_entry?;
        let path = shard.path();
        if !path.is_dir() {
            continue;
        }
        for shard_entry in fs::read_dir(&path)? {
            let entry_ref = shard_entry?;
            let blob_file = entry_ref.path();
            let bytes = entry_ref.metadata().map(|m| m.len()).unwrap_or(0);
            let _ = clear_readonly_if_needed(&blob_file);
            if fs::remove_file(&blob_file).is_ok() {
                removed += 1;
                reclaimed = reclaimed.saturating_add(bytes);
            }
        }
        let _ = fs::remove_dir(&path);
    }
    Ok(CachePruneReport {
        entries_removed: removed,
        bytes_reclaimed: reclaimed,
    })
}

pub(super) fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
