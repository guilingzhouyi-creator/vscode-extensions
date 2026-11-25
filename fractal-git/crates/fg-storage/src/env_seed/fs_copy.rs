//! Module: fg-storage::env_seed::fs_copy — Safe Directory Tree Copy & Collision Jail Helpers
//! File Path: crates/fg-storage/src/env_seed/fs_copy.rs
//! Architecture Role: Copies real seed directories while skipping reparse points/symlinks,
//!   measures byte footprints, and enforces fail-closed tracked-path collision checks.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Verifies that mounting at `mount_rel` does not shadow or nest under any tracked path.
pub(super) fn assert_no_tracked_collision(
    mount_rel: &str,
    tracked_paths: &[String],
) -> io::Result<()> {
    let mount_bytes = mount_rel.as_bytes();
    for tracked in tracked_paths {
        let tracked_bytes = tracked.as_bytes();
        let exact_match = tracked_bytes == mount_bytes;
        let nested_under_mount = tracked_bytes.len() > mount_bytes.len()
            && tracked_bytes.starts_with(mount_bytes)
            && tracked_bytes[mount_bytes.len()] == b'/';
        let mount_under_tracked = mount_bytes.len() > tracked_bytes.len()
            && mount_bytes.starts_with(tracked_bytes)
            && mount_bytes[tracked_bytes.len()] == b'/';
        if exact_match || nested_under_mount || mount_under_tracked {
            return Err(tracked_collision_err(mount_rel, tracked));
        }
    }
    Ok(())
}

/// Checks whether a filesystem entry is a symlink or Windows NTFS reparse point.
pub(super) fn is_reparse_or_symlink(path: &Path, meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    fs::read_link(path).is_ok()
}

/// Recursively copies `src_dir` into `dst_dir`, skipping reparse points and symlinks.
#[cold]
pub(super) fn copy_dir_tree_no_links(src_dir: &Path, dst_dir: &Path) -> io::Result<u64> {
    fs::create_dir_all(dst_dir)?;
    let mut total_bytes = 0u64;
    for entry_res in fs::read_dir(src_dir)? {
        let entry = entry_res?;
        let src_child = entry.path();
        let meta = fs::symlink_metadata(&src_child)?;
        if is_reparse_or_symlink(&src_child, &meta) {
            continue;
        }
        let dst_child = dst_dir.join(entry.file_name());
        if meta.is_dir() {
            total_bytes =
                total_bytes.saturating_add(copy_dir_tree_no_links(&src_child, &dst_child)?);
        } else if meta.is_file() {
            fs::copy(&src_child, &dst_child)?;
            total_bytes = total_bytes.saturating_add(meta.len());
        }
    }
    Ok(total_bytes)
}

/// Computes total regular-file bytes under `root`, ignoring symlinks and reparse points.
#[cold]
pub(super) fn dir_tree_bytes(root: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(root) else {
        return 0;
    };
    if is_reparse_or_symlink(root, &meta) {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut total = 0u64;
    for entry_res in entries.flatten() {
        total = total.saturating_add(dir_tree_bytes(&entry_res.path()));
    }
    total
}

#[cold]
fn tracked_collision_err(mount_rel: &str, tracked: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("refusing env seed mount '{mount_rel}': collides with tracked path '{tracked}'"),
    )
}

pub(super) fn mount_link_dir(mount_abs: &Path, payload_dir: &Path) -> io::Result<String> {
    #[cfg(windows)]
    {
        fg_native::create_junction(mount_abs, payload_dir).map_err(io::Error::other)?;
        Ok("ntfs_junction".to_owned())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(payload_dir, mount_abs)?;
        Ok("unix_symlink".to_owned())
    }
}

pub(super) fn encode_hex_sm3(digest: &[u8; fg_core::crypto::SM3_DIGEST_SIZE_BYTES]) -> String {
    let mut chars = String::with_capacity(digest.len() * 2);
    for &byte in digest {
        chars.push(HEX_DIGITS[(byte >> 4) as usize] as char);
        chars.push(HEX_DIGITS[(byte & 0x0f) as usize] as char);
    }
    chars
}

pub(super) fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cold]
pub(super) fn missing_source_err(source_dir: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "seed source directory does not exist: {}",
            source_dir.display()
        ),
    )
}

#[cold]
pub(super) fn seed_not_found_err(seed_id: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("environment seed '{seed_id}' not found"),
    )
}

#[cold]
pub(super) fn missing_payload_err(seed_id: &str, payload_dir: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "payload directory missing for seed '{seed_id}': {}",
            payload_dir.display()
        ),
    )
}

#[cold]
pub(super) fn already_exists_err(mount_abs: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "mount path already exists in worktree: {}",
            mount_abs.display()
        ),
    )
}
