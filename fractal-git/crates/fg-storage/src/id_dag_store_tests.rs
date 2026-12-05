use std::collections::HashMap;

use fg_algorithms::{FilesetExpr, RevsetGraph};
use fg_core::error::FractalResult;
use fg_core::models::Oid;

use super::{IdDagStore, ID_DAG_FILENAME};

struct ChainGraph {
    parents: HashMap<Oid, Vec<Oid>>,
    heads: Vec<Oid>,
}

impl RevsetGraph for ChainGraph {
    fn resolve_symbol(&self, _symbol: &str) -> FractalResult<Option<Oid>> {
        Ok(None)
    }

    fn parents(&self, commit: &Oid) -> Vec<Oid> {
        self.parents.get(commit).cloned().unwrap_or_default()
    }

    fn all_heads(&self) -> Vec<Oid> {
        self.heads.clone()
    }

    fn commit_touches_fileset(&self, _commit: &Oid, _fileset: &FilesetExpr) -> FractalResult<bool> {
        Ok(false)
    }
}

fn oid(v: u32) -> Oid {
    let mut raw = [0u8; 20];
    raw[..4].copy_from_slice(&v.to_le_bytes());
    Oid::from_bytes(raw)
}

#[test]
fn id_dag_store_roundtrip_incremental_append_and_corruption_rejection() {
    let dir = std::env::temp_dir().join(format!("fg_iddag_store_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = IdDagStore::store_path(&dir);
    assert!(path.ends_with(ID_DAG_FILENAME));
    assert!(IdDagStore::load(&path)
        .expect("missing returns None")
        .is_none());

    let mut parents = HashMap::new();
    parents.insert(oid(1), vec![]);
    parents.insert(oid(2), vec![oid(1)]);
    parents.insert(oid(3), vec![oid(2)]);

    let g1 = ChainGraph {
        parents: parents.clone(),
        heads: vec![oid(3)],
    };
    let mut dag = IdDagStore::load_or_build(&path, &g1, &g1.heads).expect("build initial");
    assert_eq!(dag.len(), 3);
    assert!(path.is_file());

    // Extend graph with a new commit and append incrementally.
    parents.insert(oid(4), vec![oid(3)]);
    let g2 = ChainGraph {
        parents,
        heads: vec![oid(4)],
    };
    assert!(IdDagStore::append_and_save(&path, &mut dag, &g2).expect("append"));
    assert!(!IdDagStore::append_and_save(&path, &mut dag, &g2).expect("idempotent"));
    assert_eq!(dag.len(), 4);

    let reloaded = IdDagStore::load(&path).expect("reload").expect("present");
    assert_eq!(reloaded.len(), 4);

    // Corrupting the payload fails closed on strict `load()`.
    let mut raw = std::fs::read(&path).expect("read txg");
    raw[8] ^= 0xFF;
    std::fs::write(&path, raw).expect("write corrupt");
    assert!(IdDagStore::load(&path).is_err());

    // While `load_or_build()` cleanly heals by rebuilding.
    let healed = IdDagStore::load_or_build(&path, &g2, &g2.heads).expect("heal");
    assert_eq!(healed.len(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}
