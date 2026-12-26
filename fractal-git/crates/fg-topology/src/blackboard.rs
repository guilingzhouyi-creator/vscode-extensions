//! Module: fg-topology — Persistent Intent Blackboard Storage
//! File Path: crates/fg-topology/src/blackboard.rs
//! Architecture Role: Manages persistent, lockless atomic disk persistence for active SubAgent intent leases
//!   under `.taxis/blackboard/<card_id>.intent.json`.
//! Dependencies & Triggers: Consumed by Taxis CLI blackboard commands and orchestrator hooks.
//! Responsibilities: Load blackboard state, atomic rename write, and expired lease pruning.
//! Exit Semantics & Design Rationale:
//!   - Atomic write via staging file prevents corrupt partial JSON reads during concurrent access.
//!   - Idempotent directory creation ensures resilient operation in fresh repositories.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::fs;
use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::blackboard::normalize_lease_path;
use fg_core::models::{BlackboardCollision, CardBlackboard, IntentLease};
use fg_core::path_matches_scope;
use fg_native::container::ContainerFileLock;

/// Directory name under `.git` or `.taxis` storing active intent blackboards.
pub const BLACKBOARD_DIR: &str = "blackboard";

/// Alias for [`BlackboardCollision`] returned by lease collision queries.
pub type LeaseCollision = BlackboardCollision;

/// Disk storage driver for Card-scoped intent blackboards.
#[derive(Debug, Clone)]
pub struct DiskBlackboardStore {
    base_dir: PathBuf,
}

impl DiskBlackboardStore {
    /// Resolves the canonical blackboard directory from a `.git` or worktree path.
    pub fn resolve_dir(git_dir: impl AsRef<Path>) -> PathBuf {
        let root = git_dir.as_ref();
        if root.join(BLACKBOARD_DIR).is_dir() {
            return root.join(BLACKBOARD_DIR);
        }
        if root.join(".taxis").join(BLACKBOARD_DIR).is_dir() {
            return root.join(".taxis").join(BLACKBOARD_DIR);
        }
        if let Some(parent) = root.parent() {
            let parent_taxis = parent.join(".taxis").join(BLACKBOARD_DIR);
            if parent_taxis.is_dir() {
                return parent_taxis;
            }
        }
        root.join(BLACKBOARD_DIR)
    }

    /// Creates a store instance rooted at `git_dir`.
    pub fn new(git_dir: impl AsRef<Path>) -> Self {
        Self {
            base_dir: Self::resolve_dir(git_dir),
        }
    }

    /// Returns the resolved base directory for blackboards.
    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    /// Resolves the filesystem path for a specific Card blackboard.
    pub fn card_path(&self, card_id: &str) -> PathBuf {
        let safe_name = card_id.replace(['/', '\\', ':'], "_");
        self.base_dir.join(format!("{safe_name}.intent.json"))
    }

    /// Resolves the filesystem lock path for a specific Card blackboard.
    pub fn lock_path(&self, card_id: &str) -> PathBuf {
        self.card_path(card_id).with_extension("json.lock")
    }

    /// Executes an exclusive locked read-modify-write transaction on a Card blackboard.
    pub fn update_card<F, R>(&self, card_id: &str, cell_id: &str, mutate: F) -> FractalResult<R>
    where
        F: FnOnce(&mut CardBlackboard) -> FractalResult<(bool, R)>,
    {
        fs::create_dir_all(&self.base_dir).map_err(FractalError::Io)?;
        let lock_file = self.lock_path(card_id);
        let _guard = ContainerFileLock::acquire(&lock_file, 5000).map_err(|err| match err {
            fg_native::NativeError::Io(io_err) => FractalError::Io(io_err),
            other => FractalError::CorruptStore(format!("acquire blackboard lock: {other}")),
        })?;
        let mut board = self.load_or_create(card_id, cell_id)?;
        let (dirty, outcome) = mutate(&mut board)?;
        if dirty {
            self.save(&board)?;
        }
        Ok(outcome)
    }

    /// Loads all active card blackboards from disk, failing closed on unreadable or corrupt files.
    pub fn load_all(&self) -> FractalResult<Vec<CardBlackboard>> {
        let read_dir = match fs::read_dir(&self.base_dir) {
            Ok(iter) => iter,
            Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(io_err) => return Err(FractalError::Io(io_err)),
        };
        let mut blackboards = Vec::new();
        for entry_res in read_dir {
            let entry = entry_res.map_err(FractalError::Io)?;
            let path = entry.path();
            let is_intent = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".intent.json"));
            if is_intent && path.is_file() {
                let bytes = fs::read(&path).map_err(FractalError::Io)?;
                let board =
                    serde_json::from_slice::<CardBlackboard>(&bytes).map_err(FractalError::Json)?;
                blackboards.push(board);
            }
        }
        Ok(blackboards)
    }

    /// Checks a batch of target paths against all active blackboards in a single disk scan.
    ///
    /// Enforces `agent_uid` ownership across all Cells and blackboards. Anonymous callers
    /// (`current_agent == None`) never bypass active leases, even when `current_cell` matches.
    pub fn check_paths(
        &self,
        target_paths: &[&str],
        current_agent: Option<&str>,
        current_cell: Option<&str>,
        now_ms: i64,
    ) -> FractalResult<Option<BlackboardCollision>> {
        if target_paths.is_empty() || !self.base_dir.exists() {
            return Ok(None);
        }
        let boards = self.load_all()?;
        Ok(Self::check_loaded_paths(
            &boards,
            target_paths,
            current_agent,
            current_cell,
            now_ms,
        ))
    }

    /// Checks either an explicit list of `rel_paths` or, when `None`, checks for any non-expired
    /// active lease held by another agent (full-repository mutation guard).
    pub fn check_paths_or_full(
        &self,
        rel_paths: Option<&[&str]>,
        now_ms: i64,
        current_agent: Option<&str>,
        current_cell: Option<&str>,
    ) -> FractalResult<Option<LeaseCollision>> {
        match rel_paths {
            Some(paths) => self.check_paths(paths, current_agent, current_cell, now_ms),
            None => {
                if !self.base_dir.exists() {
                    return Ok(None);
                }
                let boards = self.load_all()?;
                Ok(find_any_active_lease_collision(
                    &boards,
                    now_ms,
                    current_agent,
                ))
            }
        }
    }

    /// Evaluates a batch of target paths against preloaded blackboards without extra disk I/O.
    #[must_use]
    pub fn check_loaded_paths(
        boards: &[CardBlackboard],
        target_paths: &[&str],
        current_agent: Option<&str>,
        _current_cell: Option<&str>,
        now_ms: i64,
    ) -> Option<BlackboardCollision> {
        if target_paths.is_empty() {
            return None;
        }
        let has_active_foreign = boards.iter().any(|board| {
            board.active_leases.iter().any(|lease| {
                !lease.is_expired(now_ms)
                    && !current_agent.is_some_and(|agent| agent == lease.agent_uid)
            })
        });
        if !has_active_foreign {
            return None;
        }
        let normalized_targets: Vec<(&str, String)> = target_paths
            .iter()
            .map(|&raw| (raw, normalize_lease_path(raw)))
            .collect();
        for board in boards {
            for lease in &board.active_leases {
                if lease.is_expired(now_ms) {
                    continue;
                }
                if current_agent.is_some_and(|agent| agent == lease.agent_uid) {
                    continue;
                }
                if let Some(collision) = find_lease_collision(lease, &normalized_targets, now_ms) {
                    return Some(collision);
                }
            }
        }
        None
    }

    /// Checks if writing to `target_path` is blocked by an active lease held by another Agent.
    ///
    /// Non-conflicting writes (no lease, or same Agent) return `Ok(None)`.
    pub fn assert_write_permitted(
        &self,
        target_path: &str,
        current_agent: Option<&str>,
        current_cell: Option<&str>,
        now_ms: i64,
    ) -> FractalResult<Option<BlackboardCollision>> {
        self.check_paths(&[target_path], current_agent, current_cell, now_ms)
    }

    /// Loads the active blackboard for `card_id`, creating a new empty instance if absent.
    pub fn load_or_create(&self, card_id: &str, cell_id: &str) -> FractalResult<CardBlackboard> {
        let path = self.card_path(card_id);
        if !path.is_file() {
            return Ok(CardBlackboard::new(cell_id, card_id));
        }

        let bytes = fs::read(&path).map_err(FractalError::Io)?;
        let board: CardBlackboard = serde_json::from_slice(&bytes).map_err(FractalError::Json)?;

        Ok(board)
    }

    /// Atomically persists the blackboard state to disk using a unique temporary file.
    pub fn save(&self, board: &CardBlackboard) -> FractalResult<()> {
        let target_path = self.card_path(&board.card_id);
        let json_bytes = serde_json::to_vec_pretty(board).map_err(FractalError::Json)?;
        fg_core::write_file_atomic(&target_path, &json_bytes, false).map_err(FractalError::Io)
    }

    /// Removes a blackboard file when a Card worktree is reclaimed or merged.
    pub fn remove(&self, card_id: &str) -> FractalResult<()> {
        let path = self.card_path(card_id);
        if path.is_file() {
            fs::remove_file(&path).map_err(FractalError::Io)?;
        }
        Ok(())
    }
}

fn find_lease_collision(
    lease: &IntentLease,
    normalized_targets: &[(&str, String)],
    now_ms: i64,
) -> Option<BlackboardCollision> {
    let norm_lease = normalize_lease_path(&lease.file_path);
    for (raw_target, norm_target) in normalized_targets {
        let covers = norm_lease == "*"
            || norm_target == "*"
            || norm_lease == *norm_target
            || path_matches_scope(norm_target, &norm_lease)
            || path_matches_scope(&norm_lease, norm_target);
        if covers {
            return Some(build_collision(lease, raw_target, now_ms));
        }
    }
    None
}

fn find_any_active_lease_collision(
    boards: &[CardBlackboard],
    now_ms: i64,
    current_agent: Option<&str>,
) -> Option<LeaseCollision> {
    for board in boards {
        for lease in &board.active_leases {
            if lease.is_expired(now_ms) {
                continue;
            }
            if current_agent.is_some_and(|agent| agent == lease.agent_uid) {
                continue;
            }
            return Some(build_collision(lease, &lease.file_path, now_ms));
        }
    }
    None
}

fn build_collision(lease: &IntentLease, raw_target: &str, now_ms: i64) -> BlackboardCollision {
    BlackboardCollision {
        file_path: raw_target.to_string(),
        scope_id: lease.scope_id.clone(),
        conflicting_agent: lease.agent_uid.clone(),
        conflicting_lease_id: lease.lease_id.clone(),
        remaining_ttl_seconds: lease.remaining_ttl_seconds(now_ms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fg_core::models::SymbolClaim;

    fn temp_bb_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fg_bb_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir temp bb");
        dir
    }

    #[test]
    fn anonymous_caller_in_same_cell_cannot_bypass_active_lease_and_full_check_collides() {
        let root = temp_bb_dir("anon_cell");
        let store = DiskBlackboardStore::new(&root);
        let now_ms = 1_700_000_000_000_i64;

        let mut board = store.load_or_create("card-1", "cell-alpha").expect("load");
        board
            .claim_symbol(SymbolClaim::new(
                "agent-owner",
                "src/lib.rs",
                "*",
                300,
                now_ms,
            ))
            .expect("claim");
        store.save(&board).expect("save");

        let anon_same_cell = store
            .check_paths(&["src/lib.rs"], None, Some("cell-alpha"), now_ms)
            .expect("check_paths");
        assert!(
            anon_same_cell.is_some(),
            "anonymous caller in same cell must collide with active lease"
        );

        let full_other = store
            .check_paths_or_full(None, now_ms, Some("agent-other"), Some("cell-alpha"))
            .expect("full check");
        assert!(full_other.is_some());

        let full_anon = store
            .check_paths_or_full(None, now_ms, None, Some("cell-alpha"))
            .expect("full anon");
        assert!(full_anon.is_some());

        let full_owner = store
            .check_paths_or_full(None, now_ms, Some("agent-owner"), Some("cell-alpha"))
            .expect("full owner");
        assert!(full_owner.is_none());

        let disjoint = store
            .check_paths_or_full(Some(&["docs/guide.md"]), now_ms, Some("agent-other"), None)
            .expect("disjoint");
        assert!(disjoint.is_none());

        let expired = store
            .check_paths_or_full(None, now_ms + 400_000, Some("agent-other"), None)
            .expect("expired");
        assert!(expired.is_none());

        let _ = fs::remove_dir_all(&root);
    }
}
