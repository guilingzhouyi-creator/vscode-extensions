# Taxis 10-Crate Topology, Multi-Hash Plumbing & CCD v2 Protocol

Engineering specification for `fractal-git` crate boundaries, Git binary data-protocol framing, native TAXC v2 container storage, and CCD v2 DAG operators.

---

## 1. Ten-Crate Responsibility & Boundary Matrix (`FGT-TOP-001` / `FGT-DEP-001`)

1. **`fg-core`**: Variable multi-hash `Oid` (`Sha1(20)` / `Sha256(32)` / `Sm3(32)` lossless serialization, zero `unsafe`), SM3/HMAC-SM3, zero-dependency `quality_validator` (v1 schema), typed `FractalError`, and SSOT `constants/` (`37` `FGT-*` rules); zero file I/O or locks.
2. **`fg-object`**: Borrowed zero-copy Blob/Tree/Commit/Tag codec; sort `Tree` entries with implicit trailing `0x2F` (`/`) on directories.
3. **`fg-pools`**: Thread-local 3-class `PageBufferPool` (`buffer_pool.rs`) and upfront size-checked `ByteLruCache` (`lru_cache.rs`) (`FGT-PRF-001`); legacy `object_pool`/`sandbox_pool`/`worktree_pool` removed.
4. **`fg-index`**: In-memory `InMemoryIndexTree` (`lockless_tree.rs`), pure `IndexEntry` (`entry.rs`), `ConflictStageSlot`, `RepoConfig`, `IgnoreMatcher`, and `Attributes`; legacy DIRC `.git/index` binary codec removed.
5. **`fg-native`**: TAXC v2 binary container (`META`/`HEAD`/`REFS`/`INDX`/`CONF`/`OPLG`/`PROM`/`WKTR` + optional `IDMP`), `ContainerFileLock` atomic section patching (`document_patch.rs`), `policy_vault`, `RepoLayout`, and `NativeContainerContract` (`crate-type = ["rlib"]`, no C/N-API `cdylib`).
6. **`fg-storage`**: Atomic loose ODB (`temp -> rename` into `.taxis/objects/`), windowed `PackWindowReader` with `checked_add` (`FGT-STO-001`), IDX/MIDX/`OdbRouter`, `CommitGraph`, `WalJournal`, `RepackEngine`, and TIPSE `in_place/` (including container-aware `InPlaceBundleConsumer`). Legacy `cas_backend`/`cas_bridge`/`projection/` removed.
7. **`fg-algorithms`**: 64-bit SWAR line scan, 64-line bit-parallel & Myers/Histogram diff, 256-bit Kirsch-Mitzenmacher `PathBloomFilter`, FastCDC + `apply_edits`, Elias-Fano, SpacePlan (`i128`), 5D `eloc_5d`, and CCD v2 poset operators (`FGT-ALG-001`).
8. **`fg-topology`**: 5-tier D/F-safe branch grammar (`cell/<c>/card/<k>/main`; 4-segment rejected), `DiskRefStore` backed by `repo.txc` (`native_refs.rs`), blackboard leases, HMAC-SM3 `authorizer.rs`, quarantine, linear `HierarchicalHistoryRollup`, and `TrinityManifoldEvaluator`.
9. **`fg-transport`**: Binary pkt-line/sideband codec, Smart Protocol v2 negotiation, and length-prefixed local IPC (`MockTransport` removed from production library).
10. **`fg-gate`**: Static `KernelAstVerifier` (TKCV lexical/structural checks), multi-language `audit_engine` (`ast-gate` feature), `KernelCanaryEngine` (IKCE static mutation candidates + external `MutationRunner` adapter contract), `AgentCreditController`, `policy_floor`, and pure-Rust hooks (`.git/hooks/*` shell bridge removed).

---

## 2. Git Binary Data-Protocol Framing (`FGT-OBJ-001`)

- **Loose Object**: $\text{ZlibDeflate}(\text{ASCII}(\text{kind}) \parallel \texttt{0x20} \parallel \text{ASCII}(\text{len}) \parallel \texttt{0x00} \parallel \text{payload})$, hashed over uncompressed bytes, atomically renamed into `.taxis/objects/<hex[0..2]>/<hex[2..]>`.
- **Tree Entry**: $\text{ASCII}(\text{octal\_mode}) \parallel \texttt{0x20} \parallel \text{name} \parallel \texttt{0x00} \parallel \text{raw\_oid}$, using unpadded octal modes (`100644`, `100755`, `40000`).

---

## 3. CCD v2 Cutoff & Disjoint Merge (`FGT-COR-001`)

1. **CCD v2 Negative Cutoff ($O(1)$)**: $\Phi(u) \ge \Phi(v) \land u \ne v \implies u$ cannot be an ancestor of $v$; positive reachability traverses the DAG via max-heap (`dag_walk.rs`).
2. **256-bit Path Bloom Filter**: Bitwise path probe (`16 ns` release micro-benchmark) filters unchanged commits when path filters are populated; false positives fall back to exact tree inspection.
3. **Three-Way Merge**: Disjoint path sets combine without line-level text conflict; overlapping paths run line-level three-way merge and emit structured conflict records when hunks collide.
