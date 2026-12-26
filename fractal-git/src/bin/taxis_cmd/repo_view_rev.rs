//! Module: taxis_cmd::repo_view_rev — Revision Parsing & Ancestry Walker
//! File Path: src/bin/taxis_cmd/repo_view_rev.rs
//! Architecture Role: Submodule of `RepoView` encapsulating revision resolution (`HEAD`, refs, hex
//!   prefixes, `rev:path`, `^{tree}`, `^{commit}`, `~N`/`^N`), tag peeling, and commit-tree parsing.
//! Dependencies & Triggers: Loaded as a private submodule of `src/bin/taxis_cmd/repo_view.rs`.
//! Responsibilities: Resolve revisions and tree/commit specs deterministically without child procs.
//! Exit Semantics & Design Rationale:
//!   - Preserves Git revision precedence (`HEAD` -> refs -> full/prefix hex) and cycle-bounded
//!     symref depth while keeping `repo_view.rs` under the workspace ELOC ceiling.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-OBJ-001`: Canonical Git object framing guard

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{ObjectKind, Oid};
use fg_core::traits::{OdbStore, RefStore};
use fg_object::GitTreeRef;
use fg_storage::LooseOdb;

use super::RepoView;

/// Prefix that a symbolic reference body carries before its target.
const SYMBOLIC_PREFIX: &str = "ref:";

/// Maximum number of symbolic reference hops followed before rejecting a cycle.
const MAX_SYMREF_DEPTH: usize = 32;

impl RepoView {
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
    pub(super) fn commit_parents(&self, oid: &Oid) -> FractalResult<Vec<Oid>> {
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
    pub(super) fn lookup_reference(&self, name: &str) -> FractalResult<Option<Oid>> {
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
}

/// One ancestry step read from a `~` or `^` suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AncestryStep {
    /// `~N`: follow the first parent N times; a bare `~` means once.
    FirstParent(usize),
    /// `^N`: take the N-th parent; a bare `^` means the first.
    NthParent(usize),
}

/// Splits a revision into its object-naming base and the ancestry steps that follow it.
pub(super) fn split_ancestry_suffix(revision: &str) -> (&str, Vec<AncestryStep>) {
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
pub(super) fn reference_candidates(revision: &str) -> Vec<String> {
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
pub(super) fn parse_tag_target(payload: &[u8]) -> FractalResult<Oid> {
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
