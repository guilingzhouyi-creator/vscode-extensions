//! Module: fg-storage::env_seed — Orthogonal Dependency Seed Store & Safe Mounting
//! File Path: crates/fg-storage/src/env_seed/mod.rs
//! Architecture Role: Stores shared dependency trees (`node_modules`, `target`, `.venv`) keyed
//!   by SM3 lockfile hashes under `cache/env-seeds/` and mounts them orthogonally into linked
//!   worktrees via safe Windows NTFS junctions or Unix symlinks.

pub mod codec;
mod fs_copy;
mod health;
#[cfg(test)]
mod unit_tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use fg_native::ContainerFileLock;

use crate::warm_slot_ring::remove_slot_tree_safe;

pub use codec::{
    normalize_seed_mount_rel, validate_seed_token, EnvSeedHealthSummary, EnvSeedIndex,
    EnvSeedPruneReport, EnvSeedRecord, MountOutcome, ENV_SEED_SUBDIR,
};
use fs_copy::{
    already_exists_err, assert_no_tracked_collision, copy_dir_tree_no_links, dir_tree_bytes,
    missing_payload_err, missing_source_err, mount_link_dir, seed_not_found_err,
};

pub(super) const INDEX_FILENAME: &str = "seeds.txm";
pub(super) const LOCK_FILENAME: &str = "seeds.lock";
pub(super) const PAYLOADS_DIR: &str = "payloads";
pub(super) const STAGING_DIR: &str = "staging";
pub(super) const LOCK_TIMEOUT_MS: u64 = fg_core::constants::runtime::CONTAINER_LOCK_TIMEOUT_MS;

/// Cross-worktree dependency/build seed store anchored inside `<common_dir>/cache/env-seeds`.
#[derive(Debug, Clone)]
pub struct EnvSeedStore {
    root: PathBuf,
}

impl EnvSeedStore {
    /// Opens the environment seed store beneath a repository `.taxis` common directory.
    #[must_use]
    pub fn open_for_repo(common_dir: &Path) -> Self {
        Self::open(common_dir.join(ENV_SEED_SUBDIR))
    }

    /// Opens an environment seed store rooted at an explicit directory.
    #[must_use]
    pub fn open(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Root path of this seed store.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Computes SM3 hex hash (`64` hex chars) and deterministic `seed_id` (`<kind>-<hash16>`).
    pub fn derive_identity(kind: &str, lockfile_bytes: &[u8]) -> io::Result<(String, String)> {
        validate_seed_token(kind, "kind")?;
        let digest = fg_core::crypto::sm3_hash(lockfile_bytes);
        let full_hex = fg_core::models::hex::encode_hex(&digest);
        let seed_id = format!("{kind}-{}", &full_hex[..16]);
        Ok((seed_id, full_hex))
    }

    /// Creates or refreshes a shared environment seed from `lockfile_bytes` and `source_dir`.
    pub fn create_seed(
        &self,
        kind: &str,
        lockfile_bytes: &[u8],
        source_dir: &Path,
        default_mount_path: &str,
    ) -> io::Result<EnvSeedRecord> {
        let mount_rel = normalize_seed_mount_rel(default_mount_path)?;
        if !source_dir.is_dir() {
            return Err(missing_source_err(source_dir));
        }
        let (seed_id, lockfile_hash) = Self::derive_identity(kind, lockfile_bytes)?;
        fs::create_dir_all(&self.root)?;
        let _lock = self.acquire_lock()?;

        let index_path = self.root.join(INDEX_FILENAME);
        let (mut index, _) = EnvSeedIndex::load_or_empty(&index_path)?;
        let payload_dir = self.payload_dir(&seed_id);
        let total_bytes = if payload_dir.is_dir() {
            dir_tree_bytes(&payload_dir)
        } else {
            let staging_dir = self.root.join(STAGING_DIR).join(&seed_id);
            remove_slot_tree_safe(&staging_dir)?;
            let copied_bytes = copy_dir_tree_no_links(source_dir, &staging_dir)?;
            if let Some(parent) = payload_dir.parent() {
                fs::create_dir_all(parent)?;
            }
            remove_slot_tree_safe(&payload_dir)?;
            fs::rename(&staging_dir, &payload_dir)?;
            copied_bytes
        };

        let record = EnvSeedRecord {
            seed_id: seed_id.clone(),
            kind: kind.to_owned(),
            lockfile_hash,
            default_mount_path: mount_rel,
            created_epoch: fg_core::models::current_unix_seconds_u64(),
            total_bytes,
        };
        index.records.retain(|existing| existing.seed_id != seed_id);
        index.records.push(record.clone());
        index.save_atomic(&index_path)?;
        Ok(record)
    }

    /// Lists all registered environment seeds ordered by `seed_id`.
    pub fn list_seeds(&self) -> io::Result<Vec<EnvSeedRecord>> {
        let (mut index, _) = EnvSeedIndex::load_or_empty(&self.root.join(INDEX_FILENAME))?;
        index
            .records
            .sort_by(|left, right| left.seed_id.cmp(&right.seed_id));
        Ok(index.records)
    }

    /// Mounts `seed_id` into `worktree_root` after failing closed on tracked-path collisions.
    pub fn mount_seed(
        &self,
        seed_id: &str,
        worktree_root: &Path,
        mount_rel_override: Option<&str>,
        writable_copy: bool,
        tracked_paths: &[String],
    ) -> io::Result<MountOutcome> {
        validate_seed_token(seed_id, "seed_id")?;
        let (index, corrupt) = EnvSeedIndex::load_or_empty(&self.root.join(INDEX_FILENAME))?;
        if corrupt {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "env seed index TXES CRC32C check failed",
            ));
        }
        let record = index
            .records
            .iter()
            .find(|entry| entry.seed_id == seed_id)
            .ok_or_else(|| seed_not_found_err(seed_id))?;
        let payload_dir = self.payload_dir(seed_id);
        if !payload_dir.is_dir() {
            return Err(missing_payload_err(seed_id, &payload_dir));
        }

        let mount_rel = match mount_rel_override {
            Some(override_rel) => normalize_seed_mount_rel(override_rel)?,
            None => record.default_mount_path.clone(),
        };
        assert_no_tracked_collision(&mount_rel, tracked_paths)?;

        let mount_abs = worktree_root.join(&mount_rel);
        if fs::symlink_metadata(&mount_abs).is_ok() {
            return Err(already_exists_err(&mount_abs));
        }
        if let Some(parent) = mount_abs.parent() {
            fs::create_dir_all(parent)?;
        }

        let method = if writable_copy {
            let _ = copy_dir_tree_no_links(&payload_dir, &mount_abs)?;
            "writable_copy".to_owned()
        } else {
            mount_link_dir(&mount_abs, &payload_dir)?
        };

        Ok(MountOutcome {
            seed_id: record.seed_id.clone(),
            mount_rel_path: mount_rel,
            method,
            payload_bytes: record.total_bytes,
        })
    }

    pub(super) fn payload_dir(&self, seed_id: &str) -> PathBuf {
        self.root.join(PAYLOADS_DIR).join(seed_id)
    }

    pub(super) fn acquire_lock(&self) -> io::Result<ContainerFileLock> {
        ContainerFileLock::acquire(&self.root.join(LOCK_FILENAME), LOCK_TIMEOUT_MS)
            .map_err(io::Error::other)
    }
}
