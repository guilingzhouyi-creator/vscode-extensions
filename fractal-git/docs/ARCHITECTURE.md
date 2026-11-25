# Fractal Git Architecture Specification

> **Subsystem**: Fractal Git (`fractal-git/` / Taxis)
> **Target Role**: Pure-Rust Native Version Control Kernel, Multi-Agent Topology Governance & Static Quality Gate
> **Source Pointer**: [`docs/agent-native-system-blueprint.md`](../../docs/agent-native-system-blueprint.md) §六
> **Detailed Docs Index**: [`docs/README.md`](README.md)

---

## 1. Native Repository Storage vs. Git Data-Protocol Boundary

Taxis separates **local repository state storage** from **Git binary protocol interoperability**:

- **Native `.taxis/` Repository Layout**:
  - `.taxis/repo.txc`: TAXC v2 binary sectioned container holding `8` mandatory sections (`META`, `HEAD`, `REFS`, `INDX`, `CONF`, `OPLG`, `PROM`, `WKTR`) and `1` optional section (`IDMP`), verified by CRC32C and serialized across processes via `ContainerFileLock` (`.taxis/repo.txc.lock`) + atomic temp-write/rename.
  - `.taxis/objects/`: Content-addressed object store (`LooseOdb` + Packfile v2 / IDX / MIDX).
  - `.taxis/journal/`: Write-ahead log and crash-recovery records.
  - `.taxis/.taxis-policy.{txp,seal}`: Kernel-owned policy vault.
  - **Strict absence of Git layout files**: Native `.taxis/` repositories never create `.taxis/.git`, loose `HEAD`, `refs/`, `packed-refs`, `index` (DIRC), `config` (INI), `hooks/`, `logs/`, or `worktrees/`.
- **Git Binary Data-Protocol Compatibility**:
  - Byte-identical Git object framing (`blob`, `tree` with trailing-`/` directory sort, `commit`, `tag` — verified across 57 vectors against system `git`), Packfile v2, IDX v2, MIDX, OFS/REF Delta, Git Bundle v2, `CGPH` commit-graph, and Smart Protocol v2 (`pkt-line`).
  - `git-export`, `git-import`, `--git-compat`, DIRC index codecs, and `.git/hooks/*` shell bridges are **removed**. External Git exchange happens strictly via Git bundles or Smart Protocol `fetch`/`push`.

---

## 2. Five-Tier Topological Hierarchy & Promotion Gates

Fractal Git enforces a 5-tier D/F-safe reference grammar (`crates/fg-topology/src/branch_grammar/`):

```mermaid
flowchart TD
  TRUNK["Tier 0: System Trunk (main / master)<br/>Human-approved release target"]
  INTEGRATION["Tier 1: Integration Trunk (integration / refs/fractal/trunk)<br/>Cross-cell integration gate"]
  CELL_MAIN["Tier 2: Cell Main (cell/&lt;cell&gt;/main)<br/>Domain integration branch"]
  CARD_WT["Tier 3: Canonical Card (cell/&lt;cell&gt;/card/&lt;card&gt;/main or &lt;type&gt;/&lt;cell&gt;/&lt;desc&gt;)<br/>Parent agent private branch"]
  SUB_WT["Tier 4: SubAgent Leaf (cell/&lt;cell&gt;/card/&lt;card&gt;/sub/&lt;agent&gt;)<br/>Ephemeral exploration branch"]

  TRUNK === INTEGRATION
  INTEGRATION === CELL_MAIN
  CELL_MAIN --- CARD_WT
  CARD_WT -.- SUB_WT

  subgraph TELEMETRY_CHAIN["Telemetry Audit Namespace (refs/fractal/telemetry/*)"]
    AUDIT_ROOT["Global Telemetry Chain Root"]
    AGENT_CHAIN["Per-Agent Monotonic Hash Chain"]
    AUDIT_ROOT --- AGENT_CHAIN
  end

  CARD_WT -.->|"Compact Audit Record"| AGENT_CHAIN
  SUB_WT -.->|"Verification Summary"| AGENT_CHAIN
```

### 2.1 Topology & Authority Rules
1. **Tier Isolation (`TopologyVerifier`)**: A `SubAgent` branch may only merge into its direct parent `Card` branch; attempting to promote directly to `CellMain`, `Integration`, or `System Trunk` returns `FractalError::TopologyBreach`.
2. **D/F Collision Safety**: Legacy 4-segment `cell/<cell>/card/<card>` refs are rejected because they collide with `cell/<cell>/card/<card>/sub/<agent>` paths; canonical cards end with `/main`.
3. **Human Elevation & Promotion Receipts**:
   - Advancing protected trunks via `taxis promotion` requires cryptographically verified Quality Evidence v1 receipts (`.taxis/verify-receipt.json` or a sealed Fractal Audit Tree) signed with HMAC-SM3 using an explicit 32-byte `AuthoritySecret` (see [`quality-evidence.md`](quality-evidence.md)).
   - Unverified CLI `--score`/`--cai`/`--ci-lower` claims without a verified receipt are rejected fail-closed.

---

## 3. Verification Pipeline, Quarantine & Worktree Lifecycle

```mermaid
stateDiagram-v2
  [*] --> Spawned: allocate scoped worktree (WKTR)
  Spawned --> InPreReview: enter_pre_review()
  
  state InPreReview {
    [*] --> StaticCheck: TKCV static heuristics + audit_engine
    StaticCheck --> CanaryCheck: static checks pass
    StaticCheck --> Rejected: blocking violation
    CanaryCheck --> GateApproved: measured evidence satisfies policy
    CanaryCheck --> Quarantined: deceptive / gaming / policy breach
  }

  InPreReview --> Spawned: rework requested
  InPreReview --> Quarantined: isolate patch to .taxis/quarantine/
  
  GateApproved --> Materialized: write commit to .taxis/objects/ & update repo.txc
  Materialized --> Reclaimed: remove worktree dir & taxis worktree prune
  Quarantined --> Reclaimed: taxis quarantine restore / discard
  Reclaimed --> [*]
```

### 3.1 What Each Verification Component Actually Does

| Component | Module | Actual Implemented Capability | Explicit Non-Claim / Boundary |
| :--- | :--- | :--- | :--- |
| **TKCV (`KernelAstVerifier`)** | `crates/fg-gate/src/verifier/` (`mod.rs`, `lexical.rs`) | Deterministic in-memory lexical/structural checks: Path Jail (`GUARD-JAIL-001`), string/comment-aware `LoopBraceState` alloc scan (`FGT-PRF-001` with cold error-return exemption), paired handle warnings, multi-line fn parameter checks (`Block` on single-line, `Warn` on multi-line), destructive delete guards (`GUARD-DESTR-001`). | **Not** a formal theorem prover, SMT solver, or Linux eBPF abstract interpreter. |
| **Multi-Language AST & Hardened Scanners (`audit_engine`)** | `crates/fg-gate/src/audit_engine/` | Under Cargo `ast-gate`: `oxc_parser` JS/TS checks (`.ts/.tsx/.mts/.cts/.js/.jsx/.mjs/.cjs` via `SourceType::unambiguous()`, member `*.execSync` `SEC-VUL-002`, `ExportNamed`/`ExportAll` cycles); Rust `syn` AST (`visit_impl_item_fn` + `visit_trait_item_fn`, `proc-macro2` spans, per-block `// SAFETY:`, fail-closed `FGT-VRF-001` on parse error for non-test `.rs`); two-stage O(N) `AcMatcher` + context-gated Shannon entropy (`>= 4.2`) secret scanner (`HC-SECRET`); bounded (`TAINT_VISIT_LIMIT = 64`) shell taint & PowerShell readonly shadowing (`GUARD-DESTR-001` / `GUARD-VAR-001`). | Rule-based static analysis, not semantic equivalence proof. |
| **Zero-TOCTOU Hooks & Process Isolation** | `crates/fg-gate/src/hook.rs`, `src/bin/taxis_cmd/{commit.rs,merge.rs,daemon_runtime.rs,verify_exec_job.rs}` | `HookContext::staged_blobs` (`HygieneConflictHook` + `AutoAuditHook`) audits staged index blobs rather than mutable disk copies; `merge.rs` scans clean-merge delta blobs under strict vaults; `daemon_runtime.rs` enforces strict `PolicyFloor` parity + inline security checks; `verify_exec_job.rs` (`ProcessTreeGuard`) terminates timed-out `verify --exec` process trees via Win32 Job Object or Unix `pgid`. | Process-tree termination depends on OS job/process-group boundaries. |
| **IKCE (`KernelCanaryEngine`)** | `crates/fg-gate/src/canary/mod.rs` | Text-based mutation-candidate generation (`OperatorInversion`, `BooleanFlip`, `BoundaryShift`) and tautological assertion detection (`assert!(true)`, `assert_eq!(x, x)`). | Does **not** execute code or unit tests internally; actual kill rate ($K \ge 60\%$ default) requires an external `MutationRunner` adapter, otherwise explicitly reports `unmeasured`. |
| **Bayesian Credit (`AgentCreditController`)** | `crates/fg-gate/src/credit.rs` | Jeffreys $\text{Beta}(0.5, 0.5)$ conjugate posterior mean ($\hat{\mu} = \frac{0.5 + s}{1.0 + n}$) and credible interval; threshold check (default `0.65`) and quarantine isolation (`BLOCK_GAMING_DETECTED`). | With zero measured trials, posterior mean (`0.5`) reflects only the prior; cannot upgrade unmeasured output into passing evidence. |
| **Quality Evidence v1 & Ring 1 Bridge** | `crates/fg-core/src/models/quality_evidence.rs`, `src/bin/taxis_cmd/audit_cmd/{ingest_cmd,ingest_seal}.rs` | RFC 8785 canonical JSON + structural schema validation + SM3 / HMAC-SM3 receipt signing (`AuthoritySecret`). `taxis audit ingest` ingests Ring 1 schema-v1 `AnalysisEvidence`, verifies commit `tree_oid` parity, maintains `previousEvidenceDigest` chains, and seals HMAC-SM3 `TrustedReviewReceipt` bundles into `refs/fractal/audit/...`. | Valid MAC proves key integrity only; issuer trust, freshness, and snapshot binding are validated separately by the promotion gate. |
| **Compact Telemetry Chain** | `crates/fg-topology/src/{refs,history_rollup,manifold}.rs` | Append-only compact NDJSON (`< 350B`) records linked via HMAC-SHA1 under `refs/fractal/telemetry/*`, with monotonic ref update checks and best-effort OS read-only / `chattr +a` protection. | Legacy diagnostic/history trail; lacks trial denominators and **cannot** substitute for v1 signed receipts. `chattr +a` is best-effort and requires OS privilege/filesystem support. |

### 3.2 Ring 0 (Taxis) ↔ Ring 1 (`auto-refactor` / Praxis) Dual-Layer Governance

- **Ring 0 (Version-Control Kernel, `fractal-git`)**: Owns immutable commit/object invariants, linked worktree isolation (`projections/<wt_id>/`), zero-TOCTOU staged-blob checks, policy vault enforcement, and authoritative receipt sealing (`taxis audit ingest`).
- **Ring 1 (Trajectory & Refactoring Orchestrator, `auto-refactor/src/core/praxis/`)**: Owns multi-file evolution trajectories, deep architectural/semantic analysis, and virtual `LayerVFS` staging, projecting onto Ring 0 worktrees via `TaxisWorktreeBackend` (`auto-refactor/src/core/praxis/vfs/taxis-worktree-backend.ts`) and feeding schema-v1 `AnalysisEvidence` back via `taxis-audit-bridge.ts` $\to$ `taxis audit ingest`.

---

## 4. Concurrency Model & Hot-Path I/O Architecture

Taxis does **not** eliminate all locks globally; instead, it narrows locking to atomic container commits while isolating linked worktree state:

1. **In-Memory Staging (`fg-index::InMemoryIndexTree`)**: Each caller builds an isolated `BTreeMap`-backed tree in memory and serializes canonical `GitTree` objects without holding any file lock. Borrowed views (`GitTreeRef`, `GitTreeIter::remaining_len`), `RepoView::index_cow` / `object_shared`, `IndxSection::into_entries`, and single-pass parallel status walks (`status_walk.rs`, `status_walk_subtree.rs`) paired with empty-rule `IgnoreMatcher` fast paths reduce redundant copies and NTFS directory walks.
2. **Immutable Object Writes (`.taxis/objects/`)**: Loose blobs, trees, and commits are content-addressed and written via temp-file + atomic rename; identical objects deduplicate safely without cross-process locks.
3. **Container & Linked-Worktree Persistence**: Updating shared `.taxis/repo.txc` sections (`HEAD`, `REFS`, `INDX`, `CONF`, `OPLG`, `PROM`, `WKTR`, optional `WKFL`) acquires `ContainerFileLock` (`.taxis/repo.txc.lock`), applies single-lock lazy `SectionTxn` mutations (`section_transaction.rs`), recomputes CRC32C, and atomically renames the temp file into place. Linked worktrees persist their private `HEAD`, `index.txi`, and `workflow.txw` under `<common_dir>/projections/<wt_id>/`.

---

## 5. Dual-Faced Commit Message Layout

```
+------------------------------------------------------------------+
| tree <40-char-sha1>                                              |
| parent <40-char-sha1>                                            |
| author <name> <<email>> <ts> <tz>                                |
| committer <name> <<email>> <ts> <tz>                             |
|                                                                  |
| feat(core): atomic task implementation                           |
|                                                                  |
| [Project]                                                        |
| - fractal-git                                                    |
|                                                                  |
| [Why]                                                            |
| - Resolves domain requirement card-101                           |
|                                                                  |
| [Added]                                                          |
| - Added AST-verified parsing logic                               |
|                                                                  |
| [Verification]                                                   |
| - Verified parse_node regression suite                           |
|                                                                  |
| Praxis-Agent-Meta: {"card_id":"...","score":100.0,...}           |
+------------------------------------------------------------------+
```

---

## 6. In-Place Storage Engine (TIPSE)

```
PeakDiskUsage = max(S_archive, S_extracted) + Delta_batch
```

TIPSE (`fg-storage::in_place`, `fg-algorithms::space_plan`) reduces peak disk requirements during archive extraction, bundle ingestion, and repository repacking:
- **Discrete Event SpacePlan**: Simulates minimum free-space trough using `i128` arithmetic before touching disk; fails closed (`FractalError::InsufficientDiskSpace`) when headroom is insufficient.
- **Reverse Tail-Truncation**: Extracts ZIP members from highest to lowest offset and commits batched file truncations (`SetEndOfFile` / `ftruncate`) after `fsync`.
- **Forward Hole-Punching**: Uses `FSCTL_SET_SPARSE` + `FSCTL_SET_ZERO_DATA` (Windows/NTFS) or `fallocate(FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE)` (Linux) for streaming `.tar.gz`.
- **Progressive Pack Slicing (`repack --low-disk`)**: Writes bounded pack slices (default `64 MiB`, min `1 MiB`), verifies each slice, and prunes redundant loose objects incrementally.
- **Crash Recovery**: `InPlaceJournal` (`INPLACE-ODB-WAL-v1`) + `ArchiveRestorer` (rebuilds Central Directory & EOCD on abort).

Detailed specification: [`08-taxis-in-place-storage-engine.md`](08-taxis-in-place-storage-engine.md).

---

## 7. Crate Topology & Architectural Dependency Matrix

Fractal Git is structured as 10 pure-Rust crates in a verified unidirectional DAG audited natively by `taxis audit kernel --topology --boundary` (`src/bin/taxis_cmd/audit_cmd/`, zero Node.js dependency):

```
[Presentation & Application Layer]
       src/bin/taxis.rs / ts/
               │
[Root Facade]
         src/lib.rs (rlib)
         ┌─────┴──────────────┐
         ▼                    ▼
[L3: Protocols, Gates & Topology]
       fg-gate            fg-transport
         │                    │
         └─────────┬──────────┘
                   ▼
              fg-topology
                   │
[L2: Storage, Native Container & Pools]
       ┌───────────┼───────────┐
       ▼           ▼           ▼
   fg-storage  fg-native    fg-pools
       │           │           │
       └───────────┼───────────┘
                   ▼
[L1: Leaf Plumbing & Algorithms]
       ┌───────────┼───────────┐
       ▼           ▼           ▼
   fg-index  fg-algorithms  fg-object
       │           │           │
       └───────────┼───────────┘
                   ▼
[L0: Core]       fg-core
```

| Crate | Responsibilities | Key Types / Modules |
| :--- | :--- | :--- |
| **`fg-core`** | Multi-hash `Oid`, SM3/HMAC-SM3, error types, quality evidence v1 validator, core & call-contract traits | `Oid`, `ObjectType`, `ElevationAttestation`, `FractalError`, `quality_validator`, `ActionRefusalCode`, `CallSurfaceAdapter` |
| **`fg-object`** | Git object binary serialization & borrowed zero-copy views | `GitBlob`, `GitTree`, `GitCommit`, `GitTreeRef`, `GitCommitRef`, `FileMode` |
| **`fg-index`** | In-memory staging tree, index entries, conflict slots, config/ignore/attributes | `InMemoryIndexTree`, `IndexEntry`, `ConflictStageSlot`, `RepoConfig`, `IgnoreMatcher` |
| **`fg-algorithms`** | CCD v2, PathBloom, SWAR/Myers/Histogram diff, FastCDC, Elias-Fano, SpacePlan, 3-Way Merge, policy LWW | `CcdEngine`, `FastCdc`, `SpacePlanner`, `ThreeWayMerge`, `eloc_5d`, `LwwRuleSet` |
| **`fg-pools`** | Thread-local reusable byte buffers & byte-budgeted LRU cache | `PageBufferPool`, `PooledBuffer`, `ByteLruCache` |
| **`fg-storage`** | Loose ODB, windowed Packfile/IDX/MIDX reader, `OdbRouter`, CommitGraph, WAL, Repack, TIPSE, L1/L2 caches, overlays, env seeds | `LooseOdb`, `PackWindowReader`, `OdbRouter`, `WalJournal`, `RepackEngine`, `InPlaceBundleConsumer`, `MaterializedBlobPool`, `WarmSlotRing`, `OverlayStore`, `EnvSeedStore` |
| **`fg-native`** | TAXC v2 container (`8` mandatory + `1` optional tags), `ContainerFileLock`, `policy_vault`, `RepoLayout`, NTFS junctions | `ContainerView`, `ContainerFileLock`, `RepoDocument`, `SectionTag`, `SectionPatch`, `PolicyVaultStore`, `create_junction` |
| **`fg-topology`** | 5-tier & ephemeral ref grammar, `DiskRefStore` (`native_refs`), lineage, leases, quarantine, audit rollup | `DiskRefStore`, `TopologyVerifier`, `FractalRef`, `DiskBlackboardStore`, `HierarchicalHistoryRollup`, `TrinityManifoldEvaluator` |
| **`fg-transport`** | Smart Protocol v2 (`pkt-line`) & length-prefixed local IPC | `PacketLineReader`, `IpcCodec`, `SmartProtocolHandler` |
| **`fg-gate`** | TKCV static verifier, `audit_engine` AST experts, IKCE canary, Bayesian credit, `policy_floor` | `KernelAstVerifier`, `KernelCanaryEngine`, `AgentCreditController`, `ElevationPromotionGateHook` |

---

## 8. Command Surface Highlights (`103` Active Subcommands)

| Command | Synopsis | Actual Behavior |
| :--- | :--- | :--- |
| `taxis init [--dev\|--release]` | Initialize native repository | Creates `.taxis/repo.txc` (TAXC v2), `.taxis/objects/`, `.taxis/journal/`, and `.taxis-policy.{txp,seal}` (zero `.git` layout files) |
| `taxis add` / `commit` / `status` / `diff` | Daily staging & committing | Stages into `repo.txc` `INDX`, validates commit message contract, branch/trunk authority policy, and built-in `pipeline_hooks.rs` checks |
| `taxis worktree add\|remove --recycle\|reslice` | Scoped worktree & L2 warm-slot ring | Performs zero-write full preflight, reuses sanitized `WarmSlotRing` via `reslice_slot_incremental` + NTFS Detach-on-Write, mounts `--seed-mount`, and records scope metadata in `.taxis/repo.txc` |
| `taxis vfs <read\|list\|stat\|grep\|write\|edit\|rm\|diff\|flush\|clear\|sessions>` | Zero-disk ephemeral overlay | Buffers high-frequency Agent edits in `TXOV` CRC32C overlays & L3 daemon ring, enforces scope/path jail, and flushes incrementally on demand |
| `taxis checkpoint <save\|fork\|rewind\|list\|diff\|promote>` | Isolated MCTS trial checkpoints | Anchors trials under `refs/fractal/ephemeral/*` (blocked from direct merge/push); `promote` enforces full Ring 0 commit, diff-bounds, and snapshot audit gates |
| `taxis seed <create\|list\|mount\|prune>` | Orthogonal env dependency seeds | Keys shared `node_modules`/`target`/`.venv` trees by lockfile SM3 hash (`TXES` CRC32C) and mounts via safe NTFS junctions / Unix symlinks with tracked-path collision checks |
| `taxis schema [--calls] [--group <name>]` | Machine CLI & contract catalog | Emits token-efficient CLI schema and CLI-only `CallContractSpec` / `ActionRefusalCode` metadata backed by `COMMAND_TABLE` |
| `taxis policy ext\|limits` | Native binary taxonomy & limits | Manages `FileTaxonomyPolicy` (`SourceCode`, `Documentation`, `InvalidOther`) and `FractalLimitOverrides` exclusively in encrypted binary `.taxis-policy.txp` (`TXPF` v3, HMAC-SM3, zero JSON) |
| `taxis audit kernel` | Pure-Rust kernel self-audit | Runs native workspace crate DAG (`--topology`), zero-alloc/safety boundary (`--boundary`), and quality envelope report (`--quality-report`) without Node.js |
| `taxis verify` | Static verification & receipt output | Runs static checks and emits verification report/receipt; unmeasured mutation metrics remain `null` unless executed |
| `taxis promotion request\|approve` | Protected trunk promotion | Enforces verified v1 receipt / sealed audit tree and HMAC-SM3 `AuthoritySecret` elevation check |
| `taxis quality trace\|audit` | Telemetry inspection | Reads `refs/fractal/telemetry/*`, validates HMAC-SHA1 chain continuity, and prints manifold summary |
| `taxis quarantine list\|show\|restore\|discard` | Quarantine management | Inspects, restores, or discards isolated patches under `.taxis/quarantine/` |
| `taxis bundle create\|verify\|unbundle` / `clone <bundle>` | Git data-protocol exchange | Exchanges standard Git Bundle v2 streams and initializes pure native `.taxis/` clones |
| `taxis bench [--cache\|--e2e --native-only]` | Benchmark suite & cache probes | Runs `19` micro-benchmarks (`-m 5 --verify-baseline auto`), `--cache` L1/L2/VFS workloads, or Level 4 E2E harness |

> Retired commands (`git-export`, `git-import`, `init --git-compat`, `var`, `check-attr`, `stripspace`, `am`, `format-patch`, `notes`, `replace`, `rerere`, `sparse-checkout`, `branch migrate`, `maintenance start`) fail closed with non-zero exit codes.

---

## 9. Benchmark Methodology & Scope (`src/bench/`)

1. **Micro-Benchmarks (`taxis bench -m 5 --verify-baseline auto`)**: Measures 19 isolated kernel operators (`canonical_tree_diff_streaming`, `myers_diff_swar_tokens`, `bloom_filter_path_query`, `pack_window_reader_64k_lru`, `odb_router_packed_cold_read`, etc.) with a 15% regression ratchet against `baselines/taxis-perf.<profile>.baseline.json`.
2. **Real Native CLI Benchmark (5,000 files, Linux `release`)**: See [`docs/README.md`](README.md) for measured end-to-end CLI latencies (`ls-files` `7.62 ms`, `status` `28.12 ms`, `diff --stat` `25.02 ms`, `commit` 1-file `36.45 ms`, `worktree add --mode virtual` `5.23 ms`).
3. **Single-Threaded E2E Fixture Harness (`src/bench/e2e/`)**: Compares **external `git clone` subprocess physical checkout** against **in-process Taxis bundle ingestion + in-memory sparse index mount (no working-tree file writes)** on a 6-file / 23-object (`58 KB`) deterministic fixture, plus FastCDC `apply_edits` chunk reuse and `WalJournal` + `LooseOdb` durability writes. Because the two sides measure different work (full disk checkout via subprocess vs. in-process memory mount), its ratios must be read strictly within that scope. Detailed specification: [`10-single-threaded-e2e-benchmark-and-progressive-projection.md`](10-single-threaded-e2e-benchmark-and-progressive-projection.md).
4. **Cache & Ephemeral Overlay Benchmarks (`taxis bench --cache`, `src/bench/cache_bench*.rs`)**: Evaluates local SIEVE scan resistance against FIFO (`sieve_vs_fifo_scan_resistance`), cold ODB inflation vs. L1 CAS hardlink hits (`worktree_add_cold_vs_l1_cas_hit`), 20-diff incremental warm-slot reslicing (`worktree_reslice_warm_slot_20diff`), and 100-step `TXOV` VFS overlay read/write/stat/diff persistence (`daemon_vfs_overlay_100steps`) without altering the frozen baseline metrics.

---

## 内核与外围边界判定矩阵（Kernel vs. Outer Layer Contract）

为防止 CLI 编排、宿主页脚本、跨仓临时依赖或性能测试反向渗入底层存储与门禁内核，`fractal-git` 强制执行内核准入契约：

| 层级与目录 | 归属判定 | 允许职责边界 | 硬性禁止项 |
| :--- | :--- | :--- | :--- |
| **`crates/fg-core`** (L0) | **内核底座** | 原语类型、错误体系、`BranchPolicy` 编译种子与二进制 `.taxis-policy.txp` (`TXPF v3`)、数值原语（`jeffreys_*`、Varint、`compute_shannon_entropy`）、诊断载荷 | 严禁依赖同层及以上 `fg-*` 或仓外路径 |
| **`crates/fg-object` / `fg-index` / `fg-algorithms`** (L1) | **内核算法与数据面** | SHA-1 / Blake3 / CDC / 紧凑索引 / 稀疏与阶段索引 / 纯对象模型 | 严禁工作树落盘 I/O 或 CLI 参数耦合 |
| **`crates/fg-pools` / `fg-native` / `fg-storage`** (L2) | **内核持久化与原生格式** | 原子 KV 池、TAXC v2 / `.taxis/repo.txc` / WAL / Pack / MIDX / CommitGraph / 原位压缩解压 | 严禁外部进程 `git` 兜底或松散文本元数据 |
| **`crates/fg-topology` / `fg-transport` / `fg-gate`** (L3) | **内核拓扑、传输与原生门禁** | DAG 拓扑与分形工作树生命周期、本地协议与 IPC 传输、ELOC/AST/TKCV/DiffBounds/CommitGuard 门禁 | 严禁跨仓 `path = "../../..."` 依赖（由 `FGT-DEP-001` 校验阻断）；JS 解析默认 fail-closed |
| **`src/bin/taxis_cmd/*`、`src/audit_runner/*`、`src/bench*`** | **外围交互与审计壳（Non-Kernel）** | CLI 路由、退出码映射、仓级自检报表、`bench` 基准（经 `feature = "bench"` 隔离） | 不得承载核心不变量；不得反向被 `crates/fg-*` 引用 |
| **`ts/`、`scripts/`、宿主仓 `.githooks`** | **外围工具与宿主适配（Host-Specific）** | VS Code / Node 对等胶水、PowerShell/Shell 打包、宿主仓自定义治理策略 | 内核仅保留通用 `.taxis-policy.txp` 加载器与基线常量种子 |

> **准入判定三原则**：一项能力仅在同时满足「**纯 Rust 且零仓外路径耦合**」、「**无交互式 CLI/UI 副作用**」、「**属于对象/索引/存储/拓扑/传输/不可绕过提交门禁之一**」时方可进入 `crates/fg-*`；其余一律置于 `src/bin/taxis_cmd`、`src/audit_runner`、`src/bench` 或外围脚本层。
