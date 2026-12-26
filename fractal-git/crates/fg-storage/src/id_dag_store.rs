//! Module: fg-storage::id_dag_store — Persistent Segmented IdDag On-Disk Store
//! File Path: crates/fg-storage/src/id_dag_store.rs
//! Architecture Role: Persists `.taxis/objects/info/taxis-iddag.txg` atomically with CRC32C
//!   fail-closed integrity checks, supporting fast incremental append from new tip OIDs.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-STO-001.

use std::path::{Path, PathBuf};

use fg_algorithms::{IdDag, RevsetGraph};
use fg_core::error::{FractalError, FractalResult};
use fg_core::fs_atomic::write_file_atomic;
use fg_core::models::Oid;

/// Standard relative filename inside `.taxis/objects/info/` (or `.git/objects/info/`).
pub const ID_DAG_FILENAME: &str = "taxis-iddag.txg";

/// Persistent storage manager for segmented [`IdDag`] snapshots.
pub struct IdDagStore;

impl IdDagStore {
    /// Resolves the canonical `.txg` file path beneath `objects_info_dir`.
    #[must_use]
    pub fn store_path(objects_info_dir: &Path) -> PathBuf {
        objects_info_dir.join(ID_DAG_FILENAME)
    }

    /// Loads and CRC32C-verifies an [`IdDag`] from `path`, returning `Ok(None)` when absent.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when an existing `.txg` file fails magic/version/CRC
    /// verification, or propagates unexpected I/O errors.
    pub fn load(path: &Path) -> FractalResult<Option<IdDag>> {
        let raw = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(FractalError::Io(err)),
        };
        let dag = IdDag::from_bytes(&raw).ok_or_else(|| {
            FractalError::ObjectCodec(format!(
                "corrupt or incompatible IdDag store at {}",
                path.display()
            ))
        })?;
        Ok(Some(dag))
    }

    /// Atomically persists `dag` to `path` via atomic replacement.
    ///
    /// # Errors
    ///
    /// Propagates filesystem or durability errors from [`write_file_atomic`].
    pub fn save(path: &Path, dag: &IdDag) -> FractalResult<()> {
        let bytes = dag.to_bytes();
        write_file_atomic(path, &bytes, false).map_err(FractalError::Io)
    }

    /// Loads an existing [`IdDag`] (falling back to rebuild on missing/corrupt store) and ensures
    /// all `tips` are indexed and persisted if new commits were discovered.
    ///
    /// # Errors
    ///
    /// Propagates atomic write errors when persisting updates.
    pub fn load_or_build<G: RevsetGraph>(
        path: &Path,
        graph: &G,
        tips: &[Oid],
    ) -> FractalResult<IdDag> {
        let mut dag = match Self::load(path) {
            Ok(Some(existing)) => existing,
            Ok(None) | Err(_) => IdDag::new(),
        };
        let before = dag.len();
        dag.append_tips_from_graph(graph, tips);
        if dag.len() != before || (!dag.is_empty() && !path.exists()) {
            Self::save(path, &dag)?;
        }
        Ok(dag)
    }

    /// Incrementally extends an existing [`IdDag`] with new `tips` and writes atomically when updated.
    ///
    /// # Errors
    ///
    /// Propagates load or write errors.
    pub fn append_and_save<G: RevsetGraph>(
        path: &Path,
        dag: &mut IdDag,
        graph: &G,
    ) -> FractalResult<bool> {
        let tips = graph.all_heads();
        let before = dag.len();
        dag.append_tips_from_graph(graph, &tips);
        if dag.len() == before {
            return Ok(false);
        }
        Self::save(path, dag)?;
        Ok(true)
    }
}

#[cfg(test)]
#[path = "id_dag_store_tests.rs"]
mod tests;
