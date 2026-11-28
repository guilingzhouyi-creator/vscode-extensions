//! Module: taxis_cmd::repo_view — Native Repository View
//! File Path: src/bin/taxis_cmd/repo_view.rs
//! Architecture Role: The single place the read commands obtain a repository from. Locates the git
//!   directory and worktree root, opens the native object router, and resolves revisions to objects
//!   without starting any child process.
//! Dependencies & Triggers: Built by `cat-file`, `ls-tree`, `ls-files`, `show-ref`,
//!   `for-each-ref`, `check-ignore`, `status`, and `diff`.
//! Responsibilities: Path discovery, revision resolution, tag peeling, and index loading.
//! Exit Semantics & Design Rationale:
//!   - Path discovery accepts a worktree root, a `.git` directory, or a `.taxis` directory. Callers
//!     pass whatever `--git-dir` gave them, and a command that only worked from the worktree root
//!     would fail for every script that passes an explicit repository.
//!   - Revision resolution consults `HEAD` first, then every reference, then a raw object id. Git
//!     resolves in that order too; reversing it would let a branch named like a hex string shadow
//!     the reference it names.
//!   - An unresolvable revision is an error naming the input. Returning `HEAD` or the zero id would
//!     make a typo look like a successful command against an empty repository.
//!   - The object router owns the only object cache in the process. Opening a second one per command
//!     would re-read every pack for a single lookup.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{parse_loose_header, FileMode, ObjectKind, Oid};
use fg_core::traits::{OdbStore, RefStore};
use fg_index::{AttributeSet, IgnoreMatcher};
use fg_object::GitTreeRef;
use fg_storage::{LooseOdb, OdbRouter, PackedObject};
use fg_topology::{DiskRefStore, HeadState};

use super::common::CliContext;
use super::config::RepoConfig;
use super::native_index::StagingIndex;
use super::repo_view_cache::CachedTaxcState;
pub use super::repo_view_locate::{
    locate_git_dir, read_gitdir_pointer, resolve_common_dir, resolve_work_root,
};

/// Name of the directory a Taxis-native repository keeps its metadata in.
const TAXIS_DIR_NAME: &str = ".taxis";

/// Prefix that a symbolic reference body carries before its target.
const SYMBOLIC_PREFIX: &str = "ref:";

/// Maximum number of symbolic reference hops followed before rejecting a cycle.
const MAX_SYMREF_DEPTH: usize = 32;

/// Filters internal container metadata sections and secret keys from config reads.
fn is_internal_or_secret_conf(section: &str, subsection: Option<&str>, name: &str) -> bool {
    section == "symref"
        || section == super::container_transaction::OPHEAD_CONF_SECTION
        || (section.eq_ignore_ascii_case("core")
            && subsection.is_none()
            && name.eq_ignore_ascii_case("authoritysecret"))
}

/// One opened repository, ready for read commands.
pub struct RepoView {
    git_dir: PathBuf,
    common_dir: PathBuf,
    work_root: PathBuf,
    odb: OdbRouter,
    refs: DiskRefStore,
    taxc: CachedTaxcState,
    config: OnceLock<RepoConfig>,
}

impl RepoView {
    /// Opens the repository named by the CLI context.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] when no repository can be found, and propagates object
    /// store failures.
    pub fn open(ctx: &CliContext) -> FractalResult<Self> {
        let git_dir = locate_git_dir(&ctx.git_dir)?;
        let common_dir = resolve_common_dir(&git_dir);
        let work_root = resolve_work_root(&git_dir);
        let odb = OdbRouter::open(common_dir.join("objects"))?;
        let refs = DiskRefStore::new(&git_dir);
        let taxc = CachedTaxcState::new(&git_dir);
        Ok(Self {
            git_dir,
            common_dir,
            work_root,
            odb,
            refs,
            taxc,
            config: OnceLock::new(),
        })
    }

    /// Opens the repository named by the CLI context or exits with fatal status 128.
    pub fn open_or_exit(ctx: &CliContext) -> Self {
        Self::open(ctx).unwrap_or_else(|err| super::common::fail_fatal(err))
    }

    /// Configuration values that change what a comparison reports.
    pub fn config(&self) -> RepoConfig {
        *self
            .config
            .get_or_init(|| self.taxc.load_config(&self.common_dir))
    }

    /// Directory holding `HEAD`, `objects`, and `refs`.
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Root of the working tree the repository projects onto.
    pub fn work_root(&self) -> &Path {
        &self.work_root
    }

    /// Shared common metadata directory holding `objects/`, `refs/`, and `repo.txc`.
    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }

    /// Borrowed reference to the open shared object database router.
    pub fn odb_router(&self) -> &OdbRouter {
        &self.odb
    }

    /// Cached `WKTR` registry section from `repo.txc` when present.
    ///
    /// # Errors
    ///
    /// Propagates native section decode failures.
    pub fn wktr_section(&self) -> FractalResult<Option<&fg_native::WktrSection>> {
        self.taxc.wktr_section()
    }

    /// Reads the last value for `(section, subsection, name)` from cached `repo.txc` `CONF`,
    /// falling back to `<common_dir>/config` when no native container is present.
    pub fn conf_value(
        &self,
        section: &str,
        subsection: Option<&str>,
        name: &str,
    ) -> Option<String> {
        if is_internal_or_secret_conf(section, subsection, name) {
            return None;
        }
        if let Ok(Some(conf)) = self.taxc.conf() {
            return conf.get(section, subsection, name).map(str::to_owned);
        }
        let key = fg_index::config::ConfigKey::new(section, subsection, name).ok()?;
        fg_index::config::read_value(&self.common_dir.join("config"), &key)
            .ok()
            .flatten()
    }

    /// Reads all user-visible config entries from cached `repo.txc` `CONF` or `<common_dir>/config`.
    pub fn conf_entries(&self) -> Vec<fg_index::config::ConfigEntry> {
        if let Ok(Some(conf)) = self.taxc.conf() {
            return conf
                .entries()
                .iter()
                .filter(|entry| {
                    !is_internal_or_secret_conf(
                        &entry.section,
                        entry.subsection.as_deref(),
                        &entry.name,
                    )
                })
                .filter_map(|entry| {
                    fg_index::config::ConfigKey::new(
                        &entry.section,
                        entry.subsection.as_deref(),
                        &entry.name,
                    )
                    .ok()
                    .map(|key| fg_index::config::ConfigEntry::new(key, Some(entry.value.clone())))
                })
                .collect();
        }
        super::config::read_repo_config(&self.common_dir.join("config")).unwrap_or_default()
    }

    /// Runs `visitor` against a zero-copy [`fg_native::FlatIndxView`] backed by primary
    /// `repo.txc` `INDX` or linked-worktree `index.txi`.
    ///
    /// # Errors
    ///
    /// Propagates native container/index decode errors or errors returned by `visitor`.
    pub fn with_flat_indx<R>(
        &self,
        visitor: impl FnOnce(&fg_native::FlatIndxView<'_>) -> FractalResult<R>,
    ) -> FractalResult<Option<R>> {
        match self.taxc.flat_indx()? {
            Some(flat) => visitor(&flat).map(Some),
            None => Ok(None),
        }
    }

    /// Borrowed common staging index decoded from `repo.txc` without touching linked disk files.
    ///
    /// # Errors
    ///
    /// Propagates native section decode failures.
    pub fn common_index(&self) -> FractalResult<Option<&StagingIndex>> {
        self.taxc.common_index()
    }

    /// Borrows cached primary `INDX` when on the primary worktree, owning only for linked `index.txi`.
    pub fn index_cow(&self) -> FractalResult<Option<std::borrow::Cow<'_, StagingIndex>>> {
        if !super::repo_view_locate::is_linked_worktree(&self.git_dir) {
            if let Some(idx) = self.common_index()? {
                return Ok(Some(std::borrow::Cow::Borrowed(idx)));
            }
        }
        Ok(self.index()?.map(std::borrow::Cow::Owned))
    }

    /// Lists all known `(ref_name, oid)` pairs from the cached container or loose ref store.
    ///
    /// # Errors
    ///
    /// Propagates reference-store and container decode failures.
    pub fn list_all_refs(&self) -> FractalResult<Vec<(String, Oid)>> {
        self.cached_list_all_refs()
    }

    /// Number of packs the object store currently holds.
    ///
    /// Reported by `status` so an operator can tell a loose-only store from a packed one without a
    /// second command; the router itself stays private so no caller can bypass [`Self::object`].
    pub fn pack_count(&self) -> usize {
        self.odb.pack_count()
    }

    /// Object count as Git's abbreviation heuristic measures it.
    ///
    /// Exposed so `log` and `diff` derive the same id width. Two callers computing it separately
    /// would drift the moment one of them counted loose objects, and the width is visible in every
    /// abbreviated id the tool prints.
    pub fn approximate_object_count(&self) -> usize {
        self.odb.approximate_object_count()
    }

    /// Reads an object, requiring it to exist.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when the id is absent.
    pub fn object(&self, oid: &Oid) -> FractalResult<PackedObject> {
        match self.odb.read_required(oid) {
            Ok(object) => Ok(object),
            Err(FractalError::ObjectCodec(missing_err)) => {
                // `OdbRouter` snapshots loose fanout shards at open time; mutating commands
                // (`stash`, `rebase`) that write new loose objects into fresh shards after
                // `RepoView::open` must still read them back cleanly.
                if let Ok(raw) = LooseOdb::without_cache(&self.common_dir).read_object(oid) {
                    let (kind, body) = parse_loose_header(&raw)?;
                    return Ok(PackedObject {
                        kind,
                        payload: body.to_vec(),
                    });
                }
                Err(FractalError::ObjectCodec(missing_err))
            }
            Err(other) => Err(other),
        }
    }

    /// Reads `(ObjectKind, Arc<[u8]>)` without copying cached pack/delta payloads.
    pub fn object_shared(
        &self,
        oid: &Oid,
    ) -> FractalResult<Option<(ObjectKind, std::sync::Arc<[u8]>)>> {
        match self.odb.read_shared(oid) {
            Ok(Some(hit)) => Ok(Some(hit)),
            Ok(None) | Err(FractalError::ObjectCodec(_)) => {
                if let Ok(raw) = LooseOdb::without_cache(&self.common_dir).read_object(oid) {
                    let (kind, body) = parse_loose_header(&raw)?;
                    return Ok(Some((kind, std::sync::Arc::from(body))));
                }
                Ok(None)
            }
            Err(other) => Err(other),
        }
    }

    /// Reads the uncompressed payload byte size for `oid` without inflating non-delta pack blobs.
    ///
    /// # Errors
    ///
    /// Propagates storage corruption or loose header decode failures.
    pub fn object_size(&self, oid: &Oid) -> FractalResult<Option<u64>> {
        match self.odb.read_object_size(oid) {
            Ok(Some(len)) => Ok(Some(len)),
            Ok(None) | Err(FractalError::ObjectCodec(_)) => {
                if let Ok(raw) = LooseOdb::without_cache(&self.common_dir).read_object(oid) {
                    let (_kind, body) = parse_loose_header(&raw)?;
                    return Ok(Some(body.len() as u64));
                }
                Ok(None)
            }
            Err(other) => Err(other),
        }
    }

    /// Reads the payload of a blob, requiring the object to actually be a blob.
    ///
    /// # Errors
    ///
    /// Propagates object reads, and returns [`FractalError::ObjectCodec`] when the id names a
    /// non-blob. Returning the payload of a tree here would let a caller diff two directory
    /// listings as if they were file content.
    pub fn blob_payload(&self, oid: &Oid) -> FractalResult<Vec<u8>> {
        let object = self.object(oid)?;
        if object.kind != ObjectKind::Blob {
            return Err(FractalError::ObjectCodec(format!(
                "{} is a {}, not a blob",
                oid.to_hex(),
                object.kind.as_str()
            )));
        }
        Ok(object.payload)
    }

    /// Reads the payload a comparison should use for one tree entry.
    ///
    /// A gitlink is a commit binding, not file content: Git reports its size as zero and never reads
    /// it, so an empty payload is the faithful projection. Trying to read one would fail on every
    /// repository that has a submodule, and substituting synthetic dummy bytes would make two different
    /// submodule commits look identical to the similarity score.
    ///
    /// # Errors
    ///
    /// Propagates object reads for every non-gitlink mode.
    pub fn payload_for(&self, mode: FileMode, oid: &Oid) -> FractalResult<Vec<u8>> {
        if mode == FileMode::Gitlink {
            return Ok(Vec::new());
        }
        self.blob_payload(oid)
    }

    fn cached_head_state(&self) -> FractalResult<HeadState> {
        if let Some(head) = self.taxc.head_state()? {
            return Ok(head);
        }
        self.refs.head()
    }

    fn cached_list_all_refs(&self) -> FractalResult<Vec<(String, Oid)>> {
        if let Some(list) = self.taxc.list_all_refs()? {
            return Ok(list);
        }
        self.refs.list_all()
    }

    /// Returns the symbolic reference target currently pointed to by `HEAD`, if any.
    pub(crate) fn head_symbolic_ref(&self) -> FractalResult<Option<String>> {
        if self.taxc.has_container() {
            return self.taxc.head_symbolic_ref();
        }
        self.refs.read_symbolic_ref("HEAD")
    }

    /// Resolves `HEAD` to the commit it points at, if the branch has commits.
    ///
    /// # Errors
    ///
    /// Propagates reference-store failures. An unborn branch returns `Ok(None)`.
    pub fn head_commit(&self) -> FractalResult<Option<Oid>> {
        match self.cached_head_state()? {
            HeadState::Absent => Ok(None),
            HeadState::Detached(oid) => Ok(Some(oid)),
            HeadState::Symbolic { name, target } => {
                if target.is_some() {
                    Ok(target)
                } else {
                    self.lookup_reference(&name)
                }
            }
        }
    }

    /// Resolves the effective HEAD reference name and commit OID, falling back to the active
    /// cell sandbox branch (`refs/fractal/cell/<cell>/main`) when `HEAD` itself is unborn.
    pub fn effective_head_commit(&self) -> FractalResult<Option<(String, Oid)>> {
        match self.cached_head_state()? {
            HeadState::Detached(oid) => return Ok(Some(("HEAD".to_string(), oid))),
            HeadState::Symbolic {
                name,
                target: Some(oid),
            } => {
                if let Some(advanced) = self.resolve_advanced_cell_head(&name, oid) {
                    return Ok(Some(advanced));
                }
                return Ok(Some((name, oid)));
            }
            HeadState::Symbolic { name, target: None } => {
                if let Some(oid) = self.lookup_reference(&name)? {
                    return Ok(Some((name, oid)));
                }
            }
            HeadState::Absent => {}
        }

        self.resolve_fallback_cell_head()
    }

    fn active_cell_main_ref(&self) -> String {
        if let Ok(HeadState::Symbolic { name, .. }) = self.cached_head_state() {
            if let Some(
                fg_topology::FractalRef::CellMain { cell_id }
                | fg_topology::FractalRef::CardWorktree { cell_id, .. }
                | fg_topology::FractalRef::SubAgentWorktree { cell_id, .. },
            ) = fg_topology::FractalRef::parse(&name)
            {
                return format!("refs/fractal/cell/{cell_id}/main");
            }
        }
        format!(
            "refs/fractal/cell/{}/main",
            fg_core::constants::policy::DEFAULT_CELL_ID
        )
    }

    fn resolve_advanced_cell_head(&self, name: &str, oid: Oid) -> Option<(String, Oid)> {
        if !self.taxc.has_container() || (name != "refs/heads/main" && name != "refs/heads/trunk") {
            return None;
        }
        let default_cell_ref = self.active_cell_main_ref();
        let cell_oid = self.lookup_reference(&default_cell_ref).ok().flatten()?;
        if cell_oid == oid {
            return None;
        }
        if super::commit_walk::is_ancestor_commit(self, &oid, &cell_oid) {
            return Some((default_cell_ref, cell_oid));
        }
        None
    }

    fn resolve_fallback_cell_head(&self) -> FractalResult<Option<(String, Oid)>> {
        let default_cell_ref = self.active_cell_main_ref();
        if let Some(oid) = self.lookup_reference(&default_cell_ref)? {
            return Ok(Some((default_cell_ref, oid)));
        }

        let mut cell_refs: Vec<(String, Oid)> = self
            .cached_list_all_refs()?
            .into_iter()
            .filter(|(name, _)| name.starts_with("refs/fractal/cell/"))
            .collect();
        cell_refs.sort_by(|left, right| left.0.cmp(&right.0));
        for (name, oid) in cell_refs {
            let peeled = self.peel(&oid).unwrap_or(oid);
            if let Ok(obj) = self.object(&peeled) {
                if obj.kind == ObjectKind::Commit {
                    return Ok(Some((name, peeled)));
                }
            }
        }
        Ok(None)
    }

    /// Lists local branches as `(short name, commit)`, sorted by short name.
    ///
    /// `refs/original/*` backups are excluded: `git filter-branch` writes them there, and they are
    /// not branches — a `branch` listing that includes them reports names the user never created,
    /// and a script picking the first line could then check out a backup instead of a branch.
    ///
    /// # Errors
    ///
    /// Propagates reference-store failures.
    pub fn branches(&self) -> FractalResult<Vec<(String, Oid)>> {
        let prefix = "refs/heads/";
        let compat_cell_prefix = format!(
            "refs/fractal/cell/{}/",
            fg_core::constants::policy::DEFAULT_CELL_ID
        );
        let has_native_container = self.taxc.has_container();
        let all_refs = self.cached_list_all_refs()?;
        let mut by_name: std::collections::BTreeMap<&str, Oid> = std::collections::BTreeMap::new();
        if has_native_container {
            for (name, oid) in &all_refs {
                if let Some(short) = name.strip_prefix(&compat_cell_prefix) {
                    by_name.insert(short, *oid);
                }
            }
        }
        for (name, oid) in &all_refs {
            if let Some(short) = name.strip_prefix(prefix) {
                if has_native_container {
                    if let Some(cell_oid) = by_name.get(short).copied() {
                        if cell_oid != *oid
                            && self
                                .commit_parents(&cell_oid)
                                .is_ok_and(|p| p.contains(oid))
                        {
                            continue;
                        }
                    }
                }
                by_name.insert(short, *oid);
            }
        }
        Ok(by_name
            .into_iter()
            .map(|(short, oid)| (short.to_owned(), oid))
            .collect())
    }

    /// Name of the branch `HEAD` points at, and the commit it resolves to.
    ///
    /// Returns `None` for a detached checkout: there is no branch, and reporting the most recent tag
    /// or a synthetic name would claim a symbolic position the repository does not have.
    ///
    /// # Errors
    ///
    /// Propagates reference-store failures.
    pub fn head_branch(&self) -> FractalResult<Option<(String, Option<Oid>)>> {
        const PREFIX: &str = "refs/heads/";
        match self.cached_head_state()? {
            HeadState::Symbolic { name, target } => Ok(name
                .strip_prefix(PREFIX)
                .map(|short| (short.to_string(), target))),
            HeadState::Absent | HeadState::Detached(_) => Ok(None),
        }
    }

    /// Short names of the branches checked out by linked worktrees recorded in `repo.txc` `WKTR`.
    pub fn linked_worktree_branches(&self) -> Vec<String> {
        const PREFIX: &str = "refs/heads/";
        let Ok(Some(wktr)) = self.taxc.wktr_section() else {
            return Vec::new();
        };
        wktr.records()
            .iter()
            .filter_map(|rec| {
                let wt_dir = std::path::Path::new(&rec.path).join(TAXIS_DIR_NAME);
                match DiskRefStore::new(&wt_dir).head().ok()? {
                    HeadState::Symbolic { name, .. } => {
                        name.strip_prefix(PREFIX).map(str::to_owned)
                    }
                    HeadState::Absent | HeadState::Detached(_) => None,
                }
            })
            .collect()
    }

    /// Resolves a revision expression to an object id.
    ///
    /// Accepts `HEAD`, a full reference name, a branch or tag short name, a full 40-character object
    /// id, and the ancestry suffixes `~N` and `^N`. The suffixes are resolved by walking parents
    /// from the base expression, so `HEAD~1` and `HEAD^` name the same commit.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] naming the unresolved input.
    pub fn resolve(&self, revision: &str) -> FractalResult<Oid> {
        if let Some(inner) = revision.strip_suffix("^{tree}") {
            return Ok(self.resolve_tree(inner)?.1);
        }
        if let Some(inner) = revision.strip_suffix("^{}") {
            let resolved = self.resolve(inner)?;
            return self.peel(&resolved);
        }
        if let Some(inner) = revision.strip_suffix("^{commit}") {
            let peeled = self.peel(&self.resolve(inner)?)?;
            let kind = self.object(&peeled)?.kind;
            if kind != ObjectKind::Commit {
                return Err(FractalError::ObjectCodec(format!(
                    "'{revision}' resolves to a {}, not a commit",
                    kind.as_str()
                )));
            }
            return Ok(peeled);
        }
        let (base, steps) = split_ancestry_suffix(revision);
        if steps.is_empty() {
            return self.resolve_base(base);
        }
        let mut current = self.resolve_base(base)?;
        for step in steps {
            current = self.walk_parent(current, step)?;
        }
        Ok(current)
    }

    /// Resolves a revision that may carry a ':path' tree suffix.
    ///
    /// 'git cat-file' and 'git ls-tree' accept 'rev:path', where the path is walked entry by entry
    /// inside the tree objects the revision names -- never through the worktree or the index.
    /// Walking the tree objects is what makes a committed-but-deleted file readable and what keeps
    /// a worktree edit from changing the answer; a path that only exists on disk stays unresolved.
    ///
    /// # Errors
    ///
    /// Returns FractalError::ObjectCodec when the revision does not resolve, when it names an
    /// object with no tree, or when a path component is absent from the tree.
    pub fn resolve_object_spec(&self, spec: &str) -> FractalResult<Oid> {
        let Some((revision, path)) = spec.split_once(':') else {
            return self.resolve(spec);
        };
        if revision.is_empty() {
            let normalized = path.strip_prefix("0:").unwrap_or(path);
            let found = self.with_flat_indx(|flat| {
                let entry = flat
                    .find_by_path(normalized, fg_core::models::IndexStage::Normal)
                    .or_else(|| flat.find_by_path(normalized, fg_core::models::IndexStage::Base))
                    .or_else(|| flat.find_by_path(normalized, fg_core::models::IndexStage::Ours))
                    .or_else(|| flat.find_by_path(normalized, fg_core::models::IndexStage::Theirs));
                Ok(entry.map(|rec| Oid::from_bytes(*rec.oid)))
            })?;
            return found.flatten().ok_or_else(|| {
                FractalError::ObjectCodec(format!("path '{normalized}' is not in the index"))
            });
        }
        let mut current = self.peel(&self.resolve(revision)?)?;
        let mut object = self.object(&current)?;
        if object.kind == ObjectKind::Commit {
            current = parse_commit_tree(&object.payload)?;
            object = self.object(&current)?;
        }
        if object.kind != ObjectKind::Tree {
            return Err(FractalError::ObjectCodec(format!(
                "'{revision}' resolves to a {}, which has no tree to walk",
                object.kind.as_str()
            )));
        }
        let segments: Vec<&str> = path
            .trim_matches('/')
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        if segments.is_empty() {
            return Ok(current);
        }
        let mut tree_payload = object.payload;
        for (index, segment) in segments.iter().enumerate() {
            let Some(entry) = GitTreeRef::from_bytes(&tree_payload).find_entry(segment)? else {
                return Err(FractalError::ObjectCodec(format!(
                    "path '{path}' does not exist in '{revision}'"
                )));
            };
            if index + 1 == segments.len() {
                return Ok(entry.oid);
            }
            if !entry.mode.is_tree() {
                return Err(FractalError::ObjectCodec(format!(
                    "path '{path}' does not exist in '{revision}'"
                )));
            }
            tree_payload = self.object(&entry.oid)?.payload;
        }
        Ok(current)
    }

    /// Resolves the part of a revision that names an object, without ancestry suffixes.
    fn resolve_base(&self, revision: &str) -> FractalResult<Oid> {
        if revision == "HEAD" || revision == "@" {
            if fg_core::constants::Edition::CURRENT == fg_core::constants::Edition::Engineering {
                if let Some((_, oid)) = self.effective_head_commit()? {
                    return Ok(oid);
                }
            }
            if let Some(oid) = self.head_commit()? {
                return Ok(oid);
            }
            return Err(FractalError::ObjectCodec(format!(
                "HEAD is unborn in '{}'; there is no commit to resolve",
                self.git_dir.display()
            )));
        }
        if let Ok(oid) = Oid::from_hex(revision) {
            if self.odb.read(&oid)?.is_some()
                || LooseOdb::without_cache(&self.common_dir).has_object(&oid)
            {
                return Ok(oid);
            }
            return Err(FractalError::ObjectCodec(format!(
                "object {revision} is not present in '{}'",
                self.git_dir.display()
            )));
        }
        for candidate in reference_candidates(revision) {
            if let Some(found) = self.lookup_reference(&candidate)? {
                return Ok(found);
            }
        }
        if revision.len() >= 4
            && revision.len() < 40
            && revision.bytes().all(|b| b.is_ascii_hexdigit())
        {
            let matches = self.odb.find_by_hex_prefix(revision)?;
            match matches.as_slice() {
                [single] => return Ok(*single),
                [] => {}
                many => {
                    return Err(FractalError::ObjectCodec(format!(
                        "short object name '{revision}' is ambiguous ({} candidates)",
                        many.len()
                    )));
                }
            }
        }
        Err(FractalError::ObjectCodec(format!(
            "revision '{revision}' names no reference in '{}'",
            self.git_dir.display()
        )))
    }

    /// Takes one ancestry step: `~` follows the first parent n times, `^` picks the n-th parent.
    fn walk_parent(&self, start: Oid, step: AncestryStep) -> FractalResult<Oid> {
        let mut current = start;
        match step {
            AncestryStep::FirstParent(times) => {
                for _ in 0..times {
                    let parents = self.commit_parents(&current)?;
                    current = *parents.first().ok_or_else(|| {
                        FractalError::ObjectCodec(format!(
                            "{} has no first parent; '~' cannot go further",
                            current.to_hex()
                        ))
                    })?;
                }
            }
            AncestryStep::NthParent(index) => {
                let parents = self.commit_parents(&current)?;
                let slot = index.checked_sub(1).ok_or_else(|| {
                    FractalError::ObjectCodec("'^0' is not an ancestry step".to_string())
                })?;
                current = *parents.get(slot).ok_or_else(|| {
                    FractalError::ObjectCodec(format!(
                        "{} has {} parent(s); '^{index}' is out of range",
                        current.to_hex(),
                        parents.len()
                    ))
                })?;
            }
        }
        Ok(current)
    }

    /// Reads the parent ids of a commit, peeling a tag first.
    fn commit_parents(&self, oid: &Oid) -> FractalResult<Vec<Oid>> {
        let peeled = self.peel(oid)?;
        let object = self.object(&peeled)?;
        if object.kind != ObjectKind::Commit {
            return Err(FractalError::ObjectCodec(format!(
                "{} is a {}, which has no parents",
                peeled.to_hex(),
                object.kind.as_str()
            )));
        }
        let text = std::str::from_utf8(&object.payload).map_err(|utf_err| {
            FractalError::ObjectCodec(format!("commit payload is not UTF-8: {utf_err}"))
        })?;
        let mut parents = Vec::new();
        for line in text.lines() {
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("parent ") {
                parents.push(Oid::from_hex(value.trim())?);
            }
        }
        Ok(parents)
    }

    /// Returns the id a reference records, or `None` when it does not exist.
    fn lookup_reference(&self, name: &str) -> FractalResult<Option<Oid>> {
        self.lookup_reference_depth(name, 0)
    }

    /// Recursively resolves symbolic references up to [`MAX_SYMREF_DEPTH`] hops.
    fn lookup_reference_depth(&self, name: &str, depth: usize) -> FractalResult<Option<Oid>> {
        if depth >= MAX_SYMREF_DEPTH {
            return Err(FractalError::CorruptStore(format!(
                "symbolic reference '{name}' exceeds maximum depth ({MAX_SYMREF_DEPTH}) or forms a cycle"
            )));
        }
        if let Some(resolved) = self.taxc.resolve_ref(name)? {
            return Ok(resolved);
        }
        if let Ok(Some(oid)) = self.refs.get_ref(name) {
            return Ok(Some(oid));
        }
        if let Ok(body) = std::fs::read_to_string(self.git_dir.join(name)) {
            let trimmed = body.trim();
            if let Some(target) = trimmed.strip_prefix(SYMBOLIC_PREFIX) {
                return self.lookup_reference_depth(target.trim(), depth + 1);
            }
            let first_token = trimmed.split_whitespace().next().unwrap_or(trimmed);
            if let Ok(oid) = Oid::from_hex(first_token) {
                return Ok(Some(oid));
            }
        }
        Ok(None)
    }

    /// Peels tags until a non-tag object is reached.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when a tag payload has no `object` header.
    pub fn peel(&self, oid: &Oid) -> FractalResult<Oid> {
        let mut current = *oid;
        for _ in 0..8 {
            let object = self.object(&current)?;
            if object.kind != ObjectKind::Tag {
                return Ok(current);
            }
            current = parse_tag_target(&object.payload)?;
        }
        Err(FractalError::ObjectCodec(format!(
            "tag chain starting at {} exceeds 8 links; refusing to follow further",
            oid.to_hex()
        )))
    }

    /// Resolves a revision to the tree it names, following commits and tags.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when the object is neither a tree nor a commit.
    pub fn resolve_tree(&self, revision: &str) -> FractalResult<(Oid, Oid)> {
        let resolved = self.resolve_object_spec(revision)?;
        let peeled = self.peel(&resolved)?;
        let object = self.object(&peeled)?;
        match object.kind {
            ObjectKind::Tree => Ok((resolved, peeled)),
            ObjectKind::Commit => Ok((resolved, parse_commit_tree(&object.payload)?)),
            other => Err(FractalError::ObjectCodec(format!(
                "revision '{revision}' resolves to a {}, which has no tree",
                other.as_str()
            ))),
        }
    }

    /// Resolves a revision to `(optional_commit_oid, tree_oid)` in one pass, peeling tags cleanly.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when the object is neither a tree nor a commit.
    pub fn resolve_commit_and_tree(&self, revision: &str) -> FractalResult<(Option<Oid>, Oid)> {
        let resolved = self.resolve_object_spec(revision)?;
        let peeled = self.peel(&resolved)?;
        let object = self.object(&peeled)?;
        match object.kind {
            ObjectKind::Tree => Ok((None, peeled)),
            ObjectKind::Commit => Ok((Some(peeled), parse_commit_tree(&object.payload)?)),
            other => Err(FractalError::ObjectCodec(format!(
                "revision '{revision}' resolves to a {}, which has no tree",
                other.as_str()
            ))),
        }
    }

    /// Loads the staged index from `repo.txc` `INDX` (cached per session), or `None` when absent.
    ///
    /// # Errors
    ///
    /// Propagates decode failures; a corrupt container is reported, never treated as empty.
    pub fn index(&self) -> FractalResult<Option<StagingIndex>> {
        self.taxc.load_index()
    }

    /// Returns the `repo.txc` modification time in whole seconds since the Unix epoch.
    ///
    /// Frames the racy window for stat-cache comparisons against worktree files.
    pub fn index_file_timestamp(&self) -> Option<u64> {
        self.index_file_timestamp_nanos().map(|(secs, _)| secs)
    }

    /// Returns the `repo.txc` modification time as `(seconds, subsec_nanos)` since the Unix epoch.
    pub fn index_file_timestamp_nanos(&self) -> Option<(u64, u32)> {
        if let Some(ts) = self.taxc.timestamp_nanos() {
            return Some(ts);
        }
        let metadata = fs::metadata(fg_native::container_path(&self.git_dir)).ok()?;
        metadata
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|elapsed| (elapsed.as_secs(), elapsed.subsec_nanos()))
    }

    /// Loads the ignore rules that apply to this worktree.
    ///
    /// # Errors
    ///
    /// Propagates read failures; a pattern file that cannot be read is not the same as no rules.
    pub fn ignore_matcher(&self) -> FractalResult<IgnoreMatcher> {
        IgnoreMatcher::load(&self.git_dir, &self.work_root)
    }

    /// Loads the attribute rules that apply to this worktree.
    ///
    /// # Errors
    ///
    /// Propagates read failures for the same reason [`Self::ignore_matcher`] does: an attribute file
    /// that cannot be read is not the same as one that declares nothing.
    pub fn attributes(&self) -> FractalResult<AttributeSet> {
        AttributeSet::load(&self.git_dir, &self.work_root)
    }

    /// Reads a worktree file as Git would store it, applying `text`/`eol` conversion.
    ///
    /// This is the only correct way to hash or render a worktree file. Reading raw bytes and hashing
    /// them reports every CRLF file declared `text` as wholly rewritten, because Git's own object ids
    /// are computed from the normalised bytes. `staged_oid` is the id the index records for the path,
    /// or `None` when the path is untracked; it lets the `text=auto` rule reproduce Git's refusal to
    /// convert a file whose stored blob already carries CRLF.
    ///
    /// A symlink is read through [`fs::read_link`] and never converted: its payload is a path, and a
    /// path has no line endings.
    ///
    /// # Errors
    ///
    /// Propagates worktree I/O and object reads for the staged blob.
    pub fn worktree_payload(
        &self,
        path: &str,
        mode: FileMode,
        staged_oid: Option<&Oid>,
        attributes: &AttributeSet,
    ) -> FractalResult<Vec<u8>> {
        let absolute = self.work_root.join(path);
        if mode == FileMode::Symlink {
            let target = fs::read_link(&absolute).map_err(FractalError::Io)?;
            return Ok(target.to_string_lossy().into_owned().into_bytes());
        }
        let raw = fs::read(&absolute).map_err(FractalError::Io)?;
        let action = attributes.crlf_action(path, self.config().auto_crlf());
        if action == fg_index::CrlfAction::Binary || raw.is_empty() {
            return Ok(raw);
        }
        let needs_index_crlf_check =
            action == fg_index::CrlfAction::Auto && raw.windows(2).any(|pair| pair == b"\r\n");
        let index_has_crlf = match staged_oid {
            Some(oid) if needs_index_crlf_check => self.staged_blob_has_crlf(oid),
            _ => false,
        };
        Ok(fg_index::to_git_bytes(&raw, action, index_has_crlf).into_owned())
    }

    /// Computes the Git blob OID for a worktree path in O(1) RAM via streaming SHA-1.
    ///
    /// Preserves `.gitattributes` / `core.autocrlf` / staged-blob CRLF semantics while avoiding
    /// full-file buffering and skipping ODB reads unless Pass 1 confirms non-binary CRLF text.
    ///
    /// # Errors
    ///
    /// Propagates worktree I/O or streaming length-mismatch errors.
    pub(crate) fn worktree_blob_oid_streaming(
        &self,
        rel_path: &str,
        mode: FileMode,
        staged_oid: Option<&Oid>,
        attributes: &AttributeSet,
    ) -> FractalResult<Oid> {
        let absolute = self.work_root.join(rel_path);
        if mode == FileMode::Symlink {
            let target = fs::read_link(&absolute).map_err(FractalError::Io)?;
            let target_str = target.to_string_lossy();
            return Ok(fg_core::models::compute_object_oid(
                ObjectKind::Blob,
                target_str.as_bytes(),
            ));
        }
        let stream_mode = match attributes.crlf_action(rel_path, self.config().auto_crlf()) {
            fg_index::CrlfAction::Binary => fg_core::models::StreamCrlfMode::Raw,
            fg_index::CrlfAction::Text => fg_core::models::StreamCrlfMode::ForceCrlfToLf,
            fg_index::CrlfAction::Auto => fg_core::models::StreamCrlfMode::AutoCrlfToLf,
        };
        fg_core::models::hash_worktree_file_streaming_with_mode(&absolute, stream_mode, || {
            Ok(staged_oid.is_some_and(|oid| self.staged_blob_has_crlf(oid)))
        })
    }

    fn staged_blob_has_crlf(&self, oid: &Oid) -> bool {
        // A missing blob cannot argue for deferring, and Git converts when the object is absent.
        match self.object_shared(oid) {
            Ok(Some((ObjectKind::Blob, stored))) => fg_index::blob_has_crlf(&stored),
            _ => false,
        }
    }
}

/// One ancestry step read from a `~` or `^` suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AncestryStep {
    /// `~N`: follow the first parent N times; a bare `~` means once.
    FirstParent(usize),
    /// `^N`: take the N-th parent; a bare `^` means the first.
    NthParent(usize),
}

/// Splits a revision into its object-naming base and the ancestry steps that follow it.
///
/// The split point is the first `~` or `^` outside any braces, which is where Git's revision parser
/// switches from naming an object to walking from it. A revision with no suffix yields the whole
/// input and no steps.
fn split_ancestry_suffix(revision: &str) -> (&str, Vec<AncestryStep>) {
    let mut base_end = revision.len();
    for (index, character) in revision.char_indices() {
        if character == '~' || character == '^' {
            base_end = index;
            break;
        }
    }
    let base = &revision[..base_end];
    let mut steps = Vec::new();
    let mut cursor = base_end;
    let bytes = revision.as_bytes();
    while cursor < revision.len() {
        let marker = bytes[cursor] as char;
        cursor += 1;
        let digits_start = cursor;
        while cursor < revision.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        let count = revision[digits_start..cursor].parse::<usize>().unwrap_or(1);
        match marker {
            '~' => steps.push(AncestryStep::FirstParent(count)),
            '^' => steps.push(AncestryStep::NthParent(count)),
            _ => break,
        }
    }
    (base, steps)
}

/// Candidate reference names for a short revision, in Git's resolution order.
fn reference_candidates(revision: &str) -> Vec<String> {
    if revision.starts_with("refs/") {
        return vec![revision.to_string()];
    }
    vec![
        revision.to_string(),
        format!("refs/{revision}"),
        format!("refs/tags/{revision}"),
        format!("refs/heads/{revision}"),
        format!("refs/remotes/{revision}"),
        format!("refs/remotes/{revision}/HEAD"),
        format!("refs/fractal/{revision}"),
        format!(
            "refs/fractal/cell/{}/{revision}",
            fg_core::constants::policy::DEFAULT_CELL_ID
        ),
    ]
}

/// Reads the `object` header out of an annotated tag payload.
fn parse_tag_target(payload: &[u8]) -> FractalResult<Oid> {
    let text = std::str::from_utf8(payload).map_err(|utf_err| {
        FractalError::ObjectCodec(format!("tag payload is not UTF-8: {utf_err}"))
    })?;
    for line in text.lines() {
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("object ") {
            return Oid::from_hex(value.trim());
        }
    }
    Err(FractalError::ObjectCodec(
        "tag payload has no 'object' header".to_string(),
    ))
}

/// Reads the `tree` header out of a commit payload.
pub(crate) fn parse_commit_tree(payload: &[u8]) -> FractalResult<Oid> {
    let text = std::str::from_utf8(payload).map_err(|utf_err| {
        FractalError::ObjectCodec(format!("commit payload is not UTF-8: {utf_err}"))
    })?;
    for line in text.lines() {
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("tree ") {
            return Oid::from_hex(value.trim());
        }
    }
    Err(FractalError::ObjectCodec(
        "commit payload has no 'tree' header".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        parse_commit_tree, parse_tag_target, reference_candidates, split_ancestry_suffix,
        AncestryStep,
    };
    use fg_core::models::Oid;

    #[test]
    fn a_revision_without_a_suffix_yields_no_steps() {
        let (base, steps) = split_ancestry_suffix("HEAD");
        assert_eq!(base, "HEAD");
        assert!(steps.is_empty());
    }

    #[test]
    fn a_bare_tilde_means_one_first_parent_step() {
        let (base, steps) = split_ancestry_suffix("HEAD~");
        assert_eq!(base, "HEAD");
        assert_eq!(steps, vec![AncestryStep::FirstParent(1)]);
    }

    #[test]
    fn a_counted_tilde_is_one_step_with_a_count() {
        let (base, steps) = split_ancestry_suffix("main~3");
        assert_eq!(base, "main");
        assert_eq!(steps, vec![AncestryStep::FirstParent(3)]);
    }

    #[test]
    fn a_caret_names_the_nth_parent() {
        let (base, steps) = split_ancestry_suffix("HEAD^2");
        assert_eq!(base, "HEAD");
        assert_eq!(steps, vec![AncestryStep::NthParent(2)]);
    }

    #[test]
    fn mixed_suffixes_are_kept_in_order() {
        let (base, steps) = split_ancestry_suffix("HEAD^2~2");
        assert_eq!(base, "HEAD");
        assert_eq!(
            steps,
            vec![AncestryStep::NthParent(2), AncestryStep::FirstParent(2)]
        );
    }

    #[test]
    fn resolves_a_short_name_through_the_reference_namespaces() {
        let candidates = reference_candidates("main");
        assert!(candidates.contains(&"refs/heads/main".to_string()));
        assert!(candidates.contains(&"refs/tags/main".to_string()));
    }

    #[test]
    fn resolves_short_fractal_coordinates_across_heads_and_fractal_namespaces() {
        let candidates = reference_candidates("cell/core/card/k1/main");
        assert!(candidates.contains(&"refs/heads/cell/core/card/k1/main".to_string()));
        assert!(candidates.contains(&"refs/fractal/cell/core/card/k1/main".to_string()));
    }

    #[test]
    fn a_fully_qualified_name_is_not_rewritten() {
        assert_eq!(
            reference_candidates("refs/heads/main"),
            vec!["refs/heads/main".to_string()]
        );
    }

    #[test]
    fn reads_the_tree_header_of_a_commit() {
        let payload = b"tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nparent 0000\n\nmessage\n";
        let tree = parse_commit_tree(payload).expect("parse");
        assert_eq!(tree.to_hex(), "4b825dc642cb6eb9a060e54bf8d69288fbee4904");
    }

    #[test]
    fn rejects_a_commit_without_a_tree_header() {
        assert!(parse_commit_tree(b"author x\n\nmessage\n").is_err());
    }

    #[test]
    fn reads_the_target_of_an_annotated_tag() {
        let payload =
            b"object 4b825dc642cb6eb9a060e54bf8d69288fbee4904\ntype commit\ntag v1\n\nnote\n";
        let target = parse_tag_target(payload).expect("parse");
        assert_eq!(target.to_hex(), "4b825dc642cb6eb9a060e54bf8d69288fbee4904");
    }

    #[test]
    fn a_zero_id_round_trips_through_hex_syntax() {
        assert_eq!(
            Oid::from_hex(&Oid::ZERO.to_hex()).expect("parse"),
            Oid::ZERO
        );
    }

    #[test]
    fn rejects_cyclic_symbolic_reference_without_stack_overflow() {
        let temp_dir = tempfile::tempdir().expect("tempdir");
        let git_dir = temp_dir.path().join(".git");
        std::fs::create_dir_all(git_dir.join("objects")).expect("objects");
        std::fs::create_dir_all(git_dir.join("refs/heads")).expect("refs/heads");
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/a\n").expect("write HEAD");
        std::fs::write(git_dir.join("refs/heads/a"), "ref: refs/heads/b\n").expect("write a");
        std::fs::write(git_dir.join("refs/heads/b"), "ref: refs/heads/a\n").expect("write b");

        let ctx = super::CliContext {
            git_dir: temp_dir.path().to_path_buf(),
            json_mode: false,
            args: Vec::new(),
        };
        let view = super::RepoView::open(&ctx).expect("open repo view");
        let err = view
            .lookup_reference("HEAD")
            .expect_err("cyclic symref must return typed error");
        assert!(matches!(err, fg_core::error::FractalError::CorruptStore(_)));
    }
}
