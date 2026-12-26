//! Module: fg-storage — Commit Materialization Pipeline
//! File Path: crates/fg-storage/src/commit_materializer.rs
//! Architecture Role: Turns a set of working-tree files into a durable Git commit: blob
//!   objects, hierarchical trees, the commit object itself, and the advanced reference.
//! Dependencies & Triggers: Invoked by the Taxis CLI commit dispatcher and integration tests.
//! Responsibilities: Path-relative file ingestion, canonical object persistence, ref advance.
//! Exit Semantics & Design Rationale: Every step is fallible and ordered so that a failure
//!   leaves no partially-advanced reference. Objects are content-addressed and therefore
//!   idempotent, which makes a retry after a mid-way failure safe.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-STO-001`: Storage layer crash safety guard
//! - `FGT-OBJ-001`: Git object model serialization guard

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use fg_algorithms::traverse::flatten_tree_with;
use fg_core::constants::git::{OBJ_BLOB, OBJ_COMMIT, OBJ_TREE};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{parse_loose_header, FileMode, GitSignature, ObjectKind, Oid};
use fg_core::traits::{OdbStore, RefStore};
use fg_index::InMemoryIndexTree;
use fg_object::borrowed::{GitCommitRef, GitTreeRef};
use fg_object::{GitCommit, GitTree};

/// Request describing one commit to materialize.
#[derive(Debug, Clone)]
pub struct CommitMaterializationRequest {
    /// Repository-relative paths to include, interpreted against `work_root`.
    pub files: Vec<String>,
    /// Directory that relative paths are resolved against.
    pub work_root: std::path::PathBuf,
    /// Commit message body (already validated by the caller's policy).
    pub message: String,
    /// Author signature.
    pub author: GitSignature,
    /// Git reference to advance, e.g. `refs/fractal/cell/main`.
    pub target_ref: String,
}

/// Request describing one commit materialized directly from staged index entries.
#[derive(Debug, Clone)]
pub struct IndexCommitRequest {
    /// Staged `(path, mode, blob_oid)` entries representing the complete target tree.
    pub entries: Vec<(String, FileMode, Oid)>,
    /// Commit message body (already validated by the caller's policy).
    pub message: String,
    /// Author signature.
    pub author: GitSignature,
    /// Committer signature.
    pub committer: GitSignature,
    /// Git reference to advance, e.g. `refs/heads/main`.
    pub target_ref: String,
}

/// Result of a successful materialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterializedCommit {
    /// OID of the created commit object.
    pub commit_oid: Oid,
    /// OID of the root tree.
    pub tree_oid: Oid,
    /// OIDs of every persisted blob, in input order.
    pub blob_oids: Vec<Oid>,
    /// Parent commit the new commit was chained onto, if the ref already existed.
    pub parent_oid: Option<Oid>,
    /// Git file mode recorded for each blob, in input order.
    ///
    /// The mode is observed from the working tree, so executables and symlinks keep their
    /// identity instead of being flattened to plain files. Callers that rewrite the on-disk
    /// index reuse this vector to stay consistent with the tree that was just committed.
    pub modes: Vec<FileMode>,
}

/// Writes every blob, the tree, and the commit object, leaving the reference untouched.
///
/// Callers that must surrender control to a reference-transaction hook between the object
/// writes and the reference update use this phase directly; otherwise prefer
/// [`materialize_commit`], which performs both steps in one call.
pub fn write_commit_objects(
    odb: &impl OdbStore,
    ref_store: &impl RefStore,
    request: &CommitMaterializationRequest,
) -> FractalResult<MaterializedCommit> {
    write_commit_objects_inner(odb, ref_store, request, &[])
}

/// Writes every blob, the tree, and a commit object, appending extra parents after the
/// reference's current parent.
///
/// A merge commit is the only caller that needs more than one parent: the first parent
/// stays the tip of the target reference and every entry of additional_parents follows
/// in order. The reference itself is left untouched, matching write_commit_objects'
/// contract.
pub fn write_commit_objects_with_parents(
    odb: &impl OdbStore,
    ref_store: &impl RefStore,
    request: &CommitMaterializationRequest,
    additional_parents: &[Oid],
) -> FractalResult<MaterializedCommit> {
    write_commit_objects_inner(odb, ref_store, request, additional_parents)
}

/// Persists all hierarchical Git tree objects from `index_tree` in a single sort, serialize, and
/// SHA-1 pass per directory (`FGT-PRF-001`), returning the root tree OID.
pub fn persist_index_tree(
    index_tree: &InMemoryIndexTree,
    odb: &(impl OdbStore + ?Sized),
) -> FractalResult<Oid> {
    let oid = index_tree
        .write_tree_with_payload_persister(|payload| odb.write_object_nosync(OBJ_TREE, payload))?;
    odb.sync_batch();
    Ok(oid)
}

/// Serializes `commit` (including optional `Praxis-Agent-Meta`, `FGT-OBJ-001`), persists it to
/// `odb`, and verifies that the stored OID agrees with `commit.oid()`.
pub fn persist_commit_object(
    commit: &GitCommit,
    odb: &(impl OdbStore + ?Sized),
) -> FractalResult<Oid> {
    let commit_oid = odb.write_object_nosync(OBJ_COMMIT, &commit.to_payload())?;
    if commit_oid != *commit.oid() {
        return Err(FractalError::HashMismatch {
            expected: commit.oid_hex(),
            actual: commit_oid.to_hex(),
        });
    }
    odb.sync_batch();
    Ok(commit_oid)
}

/// Writes tree objects and a commit object directly from staged `(path, mode, oid)` index entries.
///
/// Unlike [`write_commit_objects_with_parents`], which hashes working-tree files on top of the
/// parent commit's tree, this function builds the tree strictly from the staged entries already
/// recorded in `.git/index` (or `repo.txc`). That preserves staged deletions and partial staging
/// without absorbing unstaged working-tree edits.
pub fn write_index_commit_objects_with_parents(
    odb: &impl OdbStore,
    ref_store: &impl RefStore,
    request: &IndexCommitRequest,
    additional_parents: &[Oid],
) -> FractalResult<MaterializedCommit> {
    let parent_oid = ref_store.get_ref(&request.target_ref)?;
    let mut parent_oids: Vec<Oid> = parent_oid.iter().copied().collect();
    parent_oids.extend(additional_parents.iter().copied());

    let mut sorted: Vec<(&str, FileMode, Oid)> = Vec::with_capacity(request.entries.len());
    let mut blob_oids = Vec::with_capacity(request.entries.len());
    let mut modes = Vec::with_capacity(request.entries.len());
    for (path, mode, oid) in &request.entries {
        fg_core::validate_repo_relative_path(path)?;
        sorted.push((path.as_str(), *mode, *oid));
        blob_oids.push(*oid);
        modes.push(*mode);
    }
    sort_dedup_last_wins(&mut sorted);

    let parent_tree_oid = parent_oid.and_then(|oid| read_commit_tree_oid(odb, &oid).ok().flatten());
    let tree_oid = IncrementalTreeBuilder::build_tree(odb, false, parent_tree_oid, &sorted)?;

    let commit = GitCommit::new(
        tree_oid,
        parent_oids,
        request.author.clone(),
        request.committer.clone(),
        request.message.clone(),
        None,
    );
    let commit_oid = persist_commit_object(&commit, odb)?;

    Ok(MaterializedCommit {
        commit_oid,
        tree_oid,
        blob_oids,
        parent_oid,
        modes,
    })
}

fn write_commit_objects_inner(
    odb: &impl OdbStore,
    ref_store: &impl RefStore,
    request: &CommitMaterializationRequest,
    additional_parents: &[Oid],
) -> FractalResult<MaterializedCommit> {
    if request.files.is_empty() {
        return Err(FractalError::ObjectCodec(
            "commit must include at least one file".into(),
        ));
    }

    let parent_oid = ref_store.get_ref(&request.target_ref)?;
    let mut parent_oids: Vec<Oid> = parent_oid.iter().copied().collect();
    parent_oids.extend(additional_parents.iter().copied());

    let parent_tree_oid = match parent_oid {
        Some(parent_commit_oid) => read_commit_tree_oid(odb, &parent_commit_oid)?,
        None => None,
    };

    let mut blob_oids = Vec::with_capacity(request.files.len());
    let mut modes = Vec::with_capacity(request.files.len());
    let mut normalized_paths = Vec::with_capacity(request.files.len());

    for relative_path in &request.files {
        let absolute_path = fg_core::safe_join(&request.work_root, relative_path)?;
        let mode = staged_file_mode(&absolute_path, relative_path)?;
        let payload = read_staged_file(&absolute_path, relative_path, mode)?;
        let persisted_oid = odb.write_object_nosync(OBJ_BLOB, &payload)?;
        let trimmed = relative_path.trim_matches('/');
        if trimmed.is_empty() {
            return Err(FractalError::IndexConflict(
                "Cannot stage empty file path".into(),
            ));
        }
        let norm = if trimmed.contains('\\') {
            Cow::Owned(trimmed.replace('\\', "/"))
        } else {
            Cow::Borrowed(trimmed)
        };
        normalized_paths.push((norm, mode, persisted_oid));
        blob_oids.push(persisted_oid);
        modes.push(mode);
    }

    let mut updates: Vec<_> = normalized_paths
        .iter()
        .map(|(p, m, oid)| (p.as_ref(), *m, *oid))
        .collect();
    sort_dedup_last_wins(&mut updates);
    let tree_oid = IncrementalTreeBuilder::build_tree(
        odb,
        parent_tree_oid.is_some(),
        parent_tree_oid,
        &updates,
    )?;

    let commit = GitCommit::new(
        tree_oid,
        parent_oids,
        request.author.clone(),
        request.author.clone(),
        request.message.clone(),
        None,
    );
    let commit_oid = persist_commit_object(&commit, odb)?;

    Ok(MaterializedCommit {
        commit_oid,
        tree_oid,
        blob_oids,
        parent_oid,
        modes,
    })
}

#[derive(Clone, Copy)]
struct Slot(FileMode, usize, usize, Oid);

struct IncrementalTreeBuilder<'a, O> {
    odb: &'a O,
    retain_untouched: bool,
    arena: String,
    entries: Vec<Slot>,
    buf: Vec<u8>,
}

impl<'a, O: OdbStore> IncrementalTreeBuilder<'a, O> {
    fn build_tree(
        odb: &'a O,
        retain: bool,
        parent: Option<Oid>,
        rows: &[(&str, FileMode, Oid)],
    ) -> FractalResult<Oid> {
        let mut b = Self {
            odb,
            retain_untouched: retain,
            arena: String::new(),
            entries: Vec::new(),
            buf: Vec::new(),
        };
        b.build(parent, rows, 0)
    }

    fn push(&mut self, mode: FileMode, name: &str, oid: Oid) {
        let start = self.arena.len();
        self.arena.push_str(name);
        self.entries.push(Slot(mode, start, name.len(), oid));
    }

    fn build(
        &mut self,
        parent_oid: Option<Oid>,
        entries: &[(&str, FileMode, Oid)],
        prefix_len: usize,
    ) -> FractalResult<Oid> {
        if self.retain_untouched && entries.is_empty() {
            return Ok(parent_oid.unwrap_or(Oid::ZERO));
        }
        let parent_payload = match parent_oid.filter(|oid| *oid != Oid::ZERO) {
            Some(oid) if self.retain_untouched => Some(read_tree_payload(self.odb, &oid)?),
            Some(oid) => read_tree_payload(self.odb, &oid).ok(),
            None => None,
        };
        let (entry_base, name_base) = (self.entries.len(), self.arena.len());
        let mut parent_iter = parent_payload
            .as_deref()
            .map(|payload| GitTreeRef::from_bytes(payload).iter());
        let mut parent_cur = match parent_iter.as_mut() {
            Some(stream) => stream.next().transpose()?,
            None => None,
        };

        // Single O(P + U) lockstep two-pointer merge over canonical-sorted parent tree entries
        // and incoming sorted paths.
        let mut idx = 0usize;
        while idx < entries.len() {
            let (path, mode, oid) = entries[idx];
            let rest = &path[prefix_len..];
            let (in_name, is_dir, next_idx) = if let Some((dir, _)) = rest.split_once('/') {
                let (mut end, db) = (idx + 1, dir.as_bytes());
                while end < entries.len() {
                    let rb = &entries[end].0.as_bytes()[prefix_len..];
                    if rb.len() <= db.len() || rb[db.len()] != b'/' || !rb.starts_with(db) {
                        break;
                    }
                    end += 1;
                }
                (dir, true, end)
            } else {
                (rest, false, idx + 1)
            };

            let mut matched_parent_sub = None;
            while let Some(ex) = parent_cur {
                let cmp = if ex.name == in_name {
                    Ordering::Equal
                } else {
                    cmp_git_tree_key((ex.name, ex.mode.is_tree()), (in_name, is_dir))
                };
                match cmp {
                    Ordering::Less => {
                        if self.retain_untouched
                            && !has_opposite_incoming(
                                entries,
                                prefix_len,
                                (ex.name, !ex.mode.is_tree()),
                            )
                        {
                            self.push(ex.mode, ex.name, ex.oid);
                        }
                        parent_cur = match parent_iter.as_mut() {
                            Some(stream) => stream.next().transpose()?,
                            None => None,
                        };
                    }
                    Ordering::Equal => {
                        if is_dir && ex.mode.is_tree() {
                            matched_parent_sub = Some(ex.oid);
                        }
                        parent_cur = match parent_iter.as_mut() {
                            Some(stream) => stream.next().transpose()?,
                            None => None,
                        };
                        break;
                    }
                    Ordering::Greater => break,
                }
            }

            if is_dir {
                let sub_oid = self.build(
                    matched_parent_sub,
                    &entries[idx..next_idx],
                    prefix_len + in_name.len() + 1,
                )?;
                self.push(FileMode::Directory, in_name, sub_oid);
            } else {
                self.push(mode, in_name, oid);
            }
            idx = next_idx;
        }

        if self.retain_untouched {
            while let Some(ex) = parent_cur {
                if !has_opposite_incoming(entries, prefix_len, (ex.name, !ex.mode.is_tree())) {
                    self.push(ex.mode, ex.name, ex.oid);
                }
                parent_cur = match parent_iter.as_mut() {
                    Some(stream) => stream.next().transpose()?,
                    None => None,
                };
            }
        }
        self.finalize_dir(
            entry_base,
            name_base,
            parent_oid.zip(parent_payload.as_deref()),
        )
    }

    fn finalize_dir(
        &mut self,
        eb: usize,
        nb: usize,
        parent: Option<(Oid, &[u8])>,
    ) -> FractalResult<Oid> {
        let arena = &self.arena;
        self.entries[eb..].sort_by(|a, b| {
            cmp_git_tree_key(
                (&arena[a.1..a.1 + a.2], a.0.is_tree()),
                (&arena[b.1..b.1 + b.2], b.0.is_tree()),
            )
            .then_with(|| a.0.is_tree().cmp(&b.0.is_tree()))
        });
        let unchanged = parent.and_then(|(oid, payload)| {
            let mut it = GitTreeRef::from_bytes(payload).iter();
            let same = self.entries[eb..].iter().all(|&s| {
                matches!(it.next(), Some(Ok(ex)) if ex.mode == s.0 && ex.oid == s.3 && ex.name == &self.arena[s.1..s.1 + s.2])
            });
            (same && it.next().is_none()).then_some(oid)
        });
        let out = if let Some(oid) = unchanged {
            Ok(oid)
        } else {
            self.buf.clear();
            for s in &self.entries[eb..] {
                let _ = write!(self.buf, "{} ", s.0.as_octal_str());
                self.buf
                    .extend_from_slice(&self.arena.as_bytes()[s.1..s.1 + s.2]);
                self.buf.push(0);
                self.buf.extend_from_slice(s.3.as_bytes());
            }
            self.odb.write_object_nosync(OBJ_TREE, &self.buf)
        };
        self.entries.truncate(eb);
        self.arena.truncate(nb);
        out
    }
}

/// Canonical Git tree entry comparison (directories behave as if suffixed with `'/'`).
#[inline]
fn cmp_git_tree_key(left: (&str, bool), right: (&str, bool)) -> Ordering {
    let (lb, l_tree) = (left.0.as_bytes(), left.1);
    let (rb, r_tree) = (right.0.as_bytes(), right.1);
    let shared = lb.len().min(rb.len());
    lb[..shared].cmp(&rb[..shared]).then_with(|| {
        let lc = lb.get(shared).copied().or_else(|| l_tree.then_some(b'/'));
        let rc = rb.get(shared).copied().or_else(|| r_tree.then_some(b'/'));
        lc.cmp(&rc)
    })
}

/// Checks in `O(log U)` whether sorted incoming `entries` replaces `target_name` with the
/// opposite entry kind (`want_dir`), guarding file-to-dir and dir-to-file transitions whose
/// canonical Git sort keys jump across hyphenated siblings like `foo-bar`.
fn has_opposite_incoming(
    entries: &[(&str, FileMode, Oid)],
    prefix_len: usize,
    target: (&str, bool),
) -> bool {
    let (target_name, want_dir) = target;
    if entries.is_empty() {
        return false;
    }
    if !want_dir {
        return entries
            .binary_search_by(|(path, _, _)| path[prefix_len..].cmp(target_name))
            .is_ok();
    }
    let target_bytes = target_name.as_bytes();
    let pos = entries.partition_point(|(path, _, _)| {
        let rest = &path.as_bytes()[prefix_len..];
        let shared = rest.len().min(target_bytes.len());
        match rest[..shared].cmp(&target_bytes[..shared]) {
            Ordering::Equal => rest.get(shared).copied().unwrap_or(0) < b'/',
            Ordering::Less => true,
            Ordering::Greater => false,
        }
    });
    entries.get(pos).is_some_and(|(path, _, _)| {
        let rest = &path.as_bytes()[prefix_len..];
        rest.len() > target_bytes.len()
            && rest[target_bytes.len()] == b'/'
            && rest.starts_with(target_bytes)
    })
}

fn sort_dedup_last_wins(entries: &mut Vec<(&str, FileMode, Oid)>) {
    if entries.windows(2).any(|w| w[0].0 >= w[1].0) {
        entries.sort_by(|a, b| a.0.cmp(b.0));
        entries.dedup_by(|later, earlier| {
            let dup = later.0 == earlier.0;
            if dup {
                *earlier = *later;
            }
            dup
        });
    }
}

fn read_commit_tree_oid(odb: &impl OdbStore, commit_oid: &Oid) -> FractalResult<Option<Oid>> {
    let raw = odb.read_object(commit_oid)?;
    let (kind, payload) = parse_loose_header(&raw)?;
    if kind != ObjectKind::Commit {
        return Err(FractalError::ObjectCodec("expected commit".into()));
    }
    let tree = *GitCommitRef::parse(payload)?.tree_oid();
    Ok((tree != Oid::ZERO).then_some(tree))
}

/// Reads a Git tree object payload from `odb`, stripping the loose header in-place without cloning.
fn read_tree_payload(odb: &(impl OdbStore + ?Sized), oid: &Oid) -> FractalResult<Vec<u8>> {
    let mut raw_bytes = odb.read_object(oid)?;
    let payload_len = {
        let (kind, payload) = parse_loose_header(&raw_bytes)?;
        if kind != ObjectKind::Tree {
            return Err(FractalError::ObjectCodec(format!(
                "tree walk expected 'tree' for {}, found '{}'",
                oid.to_hex(),
                kind.as_str()
            )));
        }
        payload.len()
    };
    let header_len = raw_bytes.len() - payload_len;
    raw_bytes.drain(..header_len);
    Ok(raw_bytes)
}

/// Recursively reads all entries from a Git tree hierarchy into a flat `path -> (FileMode, Oid)` map.
pub fn read_full_tree_entries(
    odb: &(impl OdbStore + ?Sized),
    root_tree_oid: &Oid,
) -> FractalResult<BTreeMap<String, (FileMode, Oid)>> {
    if *root_tree_oid == Oid::ZERO {
        return Ok(BTreeMap::new());
    }
    let mut flat = BTreeMap::new();
    flatten_tree_with(
        root_tree_oid,
        "",
        &|oid| read_tree_payload(odb, oid),
        &mut flat,
    )?;

    Ok(flat
        .into_iter()
        .map(|(path, entry)| (path, (entry.mode, entry.oid)))
        .collect())
}

/// Materializes `request` into the object database, advancing the target reference on success.
///
/// Object writes happen before the reference update so that a reader following the ref can
/// always resolve the full object graph it points at.
pub fn materialize_commit(
    odb: &impl OdbStore,
    ref_store: &impl RefStore,
    request: &CommitMaterializationRequest,
) -> FractalResult<MaterializedCommit> {
    let materialized = write_commit_objects(odb, ref_store, request)?;
    ref_store.update_ref(
        &request.target_ref,
        &materialized.commit_oid,
        materialized.parent_oid.as_ref(),
    )?;
    // The ref update is the commit's point of no return, so it is logged after the update succeeds
    // rather than before. An entry therefore means "this ref now names this commit", which is the
    // fact a post-crash audit needs to establish.
    fg_core::diag_info!(
        "fg_storage::commit",
        "ref updated: commit={} tree={} target={} parent={:?}",
        materialized.commit_oid.to_hex(),
        materialized.tree_oid.to_hex(),
        request.target_ref,
        materialized.parent_oid.map(|oid| oid.to_hex())
    );
    Ok(materialized)
}

/// Observes the Git file mode that a working-tree path should be committed with.
///
/// Symbolic links are recorded with the Git symlink mode, and on Unix hosts any file whose
/// execute bit is set keeps the executable mode. Everything else, including filesystems that
/// cannot express these distinctions, stays a regular file.
fn staged_file_mode(absolute_path: &Path, relative_path: &str) -> FractalResult<FileMode> {
    let metadata = std::fs::symlink_metadata(absolute_path)
        .map_err(|stat_err| staged_file_error(stat_err, absolute_path, relative_path))?;
    if metadata.file_type().is_symlink() {
        return Ok(FileMode::Symlink);
    }
    if has_executable_bit(&metadata) {
        return Ok(FileMode::ExecutableFile);
    }
    Ok(FileMode::RegularFile)
}

/// Reports whether the host marks a file as executable.
#[cfg(unix)]
fn has_executable_bit(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

/// Reports whether the host marks a file as executable (never, on filesystems without modes).
#[cfg(not(unix))]
fn has_executable_bit(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// Reads the byte payload Git stores for one staged path.
///
/// For a regular file that is the file contents. For a symbolic link it is the link target,
/// because Git records the target text as the blob instead of following the link. Backslashes
/// are normalised to forward slashes so a Windows-created link stays readable on POSIX hosts.
fn read_staged_file(
    absolute_path: &Path,
    relative_path: &str,
    mode: FileMode,
) -> FractalResult<Vec<u8>> {
    if mode == FileMode::Symlink {
        let target = std::fs::read_link(absolute_path)
            .map_err(|link_err| staged_file_error(link_err, absolute_path, relative_path))?;
        let normalised = target.to_string_lossy().replace('\\', "/");
        return Ok(normalised.into_bytes());
    }
    std::fs::read(absolute_path)
        .map_err(|read_err| staged_file_error(read_err, absolute_path, relative_path))
}

/// Maps a filesystem failure into a diagnostic that names the staged path and its root.
fn staged_file_error(
    error: std::io::Error,
    absolute_path: &Path,
    relative_path: &str,
) -> FractalError {
    if error.kind() == std::io::ErrorKind::NotFound {
        FractalError::ObjectCodec(format!(
            "staged file '{}' does not exist under '{}'",
            relative_path,
            absolute_path.display()
        ))
    } else {
        FractalError::Io(error)
    }
}

/// Serializes tree entries into the canonical Git tree payload (type header excluded).
#[must_use]
pub fn serialize_tree_payload(tree: &GitTree) -> Vec<u8> {
    tree.to_payload()
}

/// Serializes a commit into the canonical Git commit payload (type header excluded), preserving
/// any attached `Praxis-Agent-Meta` header (`FGT-OBJ-001`).
#[must_use]
pub fn serialize_commit_payload(commit: &GitCommit) -> Vec<u8> {
    commit.to_payload()
}

#[cfg(test)]
mod tests {
    use super::{persist_commit_object, serialize_commit_payload};
    use crate::loose::LooseOdb;
    use fg_core::models::{AgentCommitMeta, GitSignature, Oid};
    use fg_object::GitCommit;

    fn test_temp_dir(prefix: &str) -> tempfile::TempDir {
        let base = std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("."))
            .join("target")
            .join("test_tmp");
        let _ = std::fs::create_dir_all(&base);
        tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(&base)
            .or_else(|_| tempfile::tempdir())
            .expect("create test tempdir")
    }

    #[test]
    fn commit_serialization_preserves_agent_meta_without_hash_mismatch() {
        let dir = test_temp_dir("commit_materializer_");
        let odb = LooseOdb::without_cache(dir.path());
        let sig = GitSignature::new("Agent", "agent@example.com", 1_700_000_000);
        let meta = AgentCommitMeta {
            card_context: fg_core::models::PraxisCardContext {
                card_id: "card-01".to_string(),
                cell_id: "cell-alpha".to_string(),
                agent_uid: "fg-refactor".to_string(),
                role: Some("refactor".to_string()),
            },
            quality_score: 98.0,
            gate_status: "PASSED".to_string(),
            timestamp_ms: 1_700_000_000_000,
        };
        let commit = GitCommit::new(
            Oid::from_bytes([0x11; 20]),
            vec![],
            sig.clone(),
            sig,
            "feat(storage): preserve agent meta\n".to_string(),
            Some(meta),
        );

        let payload = serialize_commit_payload(&commit);
        assert!(std::str::from_utf8(&payload)
            .expect("utf8")
            .contains("Praxis-Agent-Meta: "));
        let persisted = persist_commit_object(&commit, &odb).expect("persist commit with meta");
        assert_eq!(persisted, *commit.oid());
    }

    use fg_core::{error::FractalResult as Fr, models::FileMode, traits::*};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    struct CountingStore(LooseOdb, AtomicUsize, std::sync::Mutex<Option<Oid>>);
    impl OdbStore for CountingStore {
        fn read_object(&self, o: &Oid) -> Fr<Vec<u8>> {
            self.0.read_object(o)
        }
        fn has_object(&self, o: &Oid) -> bool {
            self.0.has_object(o)
        }
        fn write_object(&self, k: &str, p: &[u8]) -> Fr<Oid> {
            if k == "tree" {
                self.1.fetch_add(1, Relaxed);
            }
            self.0.write_object(k, p)
        }
    }
    impl RefStore for CountingStore {
        fn get_ref(&self, _: &str) -> Fr<Option<Oid>> {
            Ok(*self.2.lock().expect("lk"))
        }
        fn delete_ref(&self, _: &str) -> Fr<bool> {
            Ok(self.2.lock().expect("lk").take().is_some())
        }
        fn update_ref(&self, _: &str, n: &Oid, _: Option<&Oid>) -> Fr<()> {
            *self.2.lock().expect("lk") = Some(*n);
            Ok(())
        }
    }

    #[test]
    fn incremental_index_materializer_matches_full_tree_sha1_and_skips_unchanged_subtrees() {
        let dir = test_temp_dir("inc_tree_");
        let st = CountingStore(LooseOdb::new(dir.path()), 0.into(), Default::default());
        let s = GitSignature::new("A", "a@e", 1);
        let (reg, exec) = (FileMode::RegularFile, FileMode::ExecutableFile);
        let mut rows = vec![
            ("foo-bar".into(), reg, Oid::from_bytes([1; 20])),
            ("foo/sub/k.txt".into(), reg, Oid::from_bytes([2; 20])),
            ("u/d/f.txt".into(), exec, Oid::from_bytes([4; 20])),
        ];
        let run = |r: &[(String, FileMode, Oid)]| {
            let mut idx = fg_index::InMemoryIndexTree::new();
            for (p, m, o) in r {
                idx.stage_oid(p, *m, *o).expect("s");
            }
            let req = super::IndexCommitRequest {
                entries: r.to_vec(),
                message: "m".into(),
                author: s.clone(),
                committer: s.clone(),
                target_ref: "refs/heads/main".into(),
            };
            let c = super::write_index_commit_objects_with_parents(&st, &st, &req, &[]).expect("c");
            (c, super::persist_index_tree(&idx, &st.0).expect("f"))
        };
        let (c1, f1) = run(&rows);
        st.update_ref("refs/heads/main", &c1.commit_oid, None)
            .expect("r");
        assert_eq!(c1.tree_oid, f1);
        st.1.store(0, Relaxed);
        rows[1].2 = Oid::from_bytes([9; 20]);
        let (c2, f2) = run(&rows);
        assert_eq!((c2.tree_oid, st.1.load(Relaxed)), (f2, 3));
    }
}
