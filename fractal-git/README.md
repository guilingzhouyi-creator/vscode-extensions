# Fractal Git (`fractal-git` / Taxis) — Agent-Native Version Control Kernel

> **Module**: `fractal-git` (Workspace Core Subsystem #4)
> **Mission**: Provide a self-contained, 10-crate pure-Rust version control kernel designed for multi-agent workflows—combining a single-file binary repository container (`.taxis/repo.txc`), Git binary data-protocol compatibility, in-memory tree assembly, TIPSE low-disk storage primitives, and in-kernel quality/policy gating.
> **Directory & Extension Contract**: [`docs/DIRECTORY_SPEC.md`](docs/DIRECTORY_SPEC.md) · **Docs Index**: [`docs/README.md`](docs/README.md)

---

## 1. Core Architectural Invariants & Boundaries

1. **Native `.taxis/` Layout vs. Git Data-Protocol Boundary**:
   - **Native on-disk layout**: Primary repositories initialized or cloned by `taxis` store metadata in a single CRC32C-verified binary container (`.taxis/repo.txc`, TAXC v2: `8` mandatory + `2` optional sections `IDMP`/`WKFL`) plus `.taxis/objects/`, `.taxis/journal/`, `.taxis/cache/worktree.txw` (`TXWC` v2 `CacheTreeNode` + `UntrackedCache` sidecar), `.taxis/diagnostics/` (`log_gc` JJ-style structured ops & ±3d anomaly traces), and `.taxis-policy.{txp,seal}` (strict `TXPF v4`, `POLICY_PAYLOAD_SCHEMA_VERSION = 4`, v2/v3 retired fail-closed; opt-in under `RepoMode::Normal`). Linked worktrees isolate their private `HEAD`, `index.txi` (`StagingIndex`), `workflow.txw` (`WkflSection`), and `cache/worktree.txw` (`TXWC` v2 sidecar) under `<common_dir>/projections/<wt_id>/` while sharing `repo.txc` (`REFS`/`CONF`/`META`/`OPLG`/`PROM`/`WKTR`), `objects/`, and policy vault. Native repositories contain **zero** `.git`, loose `HEAD`/`refs`/`index`/`config`/`hooks`/`logs`/`worktrees/` files at `.taxis/` top level.
   - **Strict data-protocol compatibility**: Git compatibility is enforced **exclusively at the binary data-protocol layer** (`blob`/`tree`/`commit`/`tag` framing verified across 57 differential vectors against system `git`, Packfile v2, IDX v2, MIDX, OFS/REF Delta, Git Bundle v2, `CGPH` commit-graph, and Smart Protocol v2 `pkt-line`). `git-export`, `git-import`, `--git-compat`, and DIRC codecs are permanently removed; exchange with external Git repositories occurs via standard `bundle` or Smart Protocol `fetch`/`push`.
2. **Concurrency & Locking Model (`FGT-LCK-001`)**:
   - **In-memory staging (`fg-index::InMemoryIndexTree`)** and **immutable CAS object writes (`.taxis/objects/`)** allow independent tree assembly without `.git/index.lock` contention; linked worktrees also isolate per-worktree staging (`index.txi`), workflow ledgers (`workflow.txw`), and hot `TXWC` v2 sidecars (`worktree.txw`).
   - **On-disk metadata persistence** serializes multi-process container mutations via an exclusive lockfile (`ContainerFileLock::acquire` / non-blocking `try_acquire` at `.taxis/repo.txc.lock`) paired with atomic single-lock section mutations (`RepoDocument::mutate_sections_atomic` / `try_mutate_sections_atomic`) and temp-write + rename (`write_atomic_with_lock`). Taxis is therefore lock-decoupled in memory and on immutable objects, while using coarse-grained atomic file locking for container consistency.
3. **In-Kernel Audit Hardening, Evidence Contracts & Ring 0 ↔ Ring 1 Bridge (`fg-gate`)**:
   - **TKCV (`KernelAstVerifier`)**: Fast in-memory lexical/structural static heuristic scanner (Path Jail confinement, string/comment-aware `LoopBraceState` allocation scan, paired handle warning, single-line vs multi-line function parameter checks, destructive delete guards), complemented by multi-language AST/rule analyzers (`audit_engine/`, using `oxc_parser` for `.ts`/`.tsx`/`.mts`/`.cts`/`.js`/`.jsx`/`.mjs`/`.cjs` with `*.execSync` & import-cycle checks, `syn` AST for Rust `impl`/`trait` methods + per-block `// SAFETY:`, 10-prefix zero-cross-product `TeddyPrefilter` + `AcMatcher` + RHS fast-reject + deferred allow-comment + entropy secret scanner `HC-SECRET`, and bounded shell taint analyzer `GUARD-DESTR-001`/`GUARD-VAR-001`). It is a deterministic static checker, not a formal theorem prover.
   - **3-Layer 16-Phase `HookPipeline` (`hook_dispatch*`) & Zero-TOCTOU Process Isolation**: `HookPipeline` orchestrates Layer 0 unconditional kernel invariants, Layer 1 `HygieneProfile`-governed built-in hooks (`HygieneConflictHook` + `AutoAuditHook` inspecting `HookContext::staged_blobs` directly rather than mutable disk copies), and Layer 2 vault-registered `CustomHookRegistry` hooks (`custom_hook_{runner,exec,proc}`); `merge`, `unarchive --to-odb` (`UnarchiveHookInput.staged_blobs`), `daemon_runtime`, and `promotion` align strict `PolicyFloor` checks; `taxis verify --exec` terminates descendant process trees cleanly via OS Job Object / `pgid` isolation (`verify_exec_job.rs`).
   - **IKCE (`KernelCanaryEngine`)**: Static mutation-candidate generator and tautological assertion detector (`assert!(true)`, `assert_eq!(x, x)`). Computing an actual kill rate ($K \ge 60\%$ default) requires an external `MutationRunner` execution adapter; without measured execution evidence it explicitly reports `unmeasured` and fails closed under policies requiring measured trials.
   - **Quality Evidence v1 & Ring 1 Ingestion**: RFC 8785 canonical JSON + SM3 / HMAC-SM3 signed receipts (`docs/quality-evidence.md`). Ring 1 analyzers (such as `auto-refactor` Praxis via `taxis-audit-bridge.ts`) ingest external schema-v1 `AnalysisEvidence` into `refs/fractal/audit/...` via `taxis audit ingest`, bound to verified commit `tree_oid`s and HMAC-SM3 receipts. Rejected or unapproved changes can be preserved as patches under `.taxis/quarantine/`.
4. **5-Tier D/F-Safe Fractal Reference Topology (`refs/fractal/*`)**:
   - System trunk (`main`/`master`) $\leftarrow$ integration trunk (`refs/fractal/trunk`) $\leftarrow$ cell mainline (`cell/<cell>/main`) $\leftarrow$ canonical card (`cell/<cell>/card/<card>/main` or 3-segment facade `<type>/<cell>/<desc>`) $\leftarrow$ subagent leaf (`cell/<cell>/card/<card>/sub/<agent>`). Legacy 4-segment `cell/<cell>/card/<card>` branches are rejected to prevent D/F path collisions.
5. **Tamper-Evident Audit Chain (`refs/fractal/telemetry/*`)**:
   - Append-only compact HMAC-SHA1 audit records (legacy diagnostic trail; non-authoritative for promotion receipts, which require v1 SM3/HMAC-SM3 receipts) with best-effort OS read-only / `chattr +a` overwrite deterrence.

---

## 2. Directory & 10-Crate Kernel Topology

> `fractal-git` is a standalone pure-Rust implementation (`crate-type = ["rlib"]`; no `gix-*` dependencies and no C/N-API `cdylib` addon).

```
fractal-git/
├── Cargo.toml                       # Rust workspace manifest (10 kernel crates, 2 release profiles)
├── package.json / tsconfig.json     # TypeScript orchestration & gate scripts
├── baselines/                       # Frozen benchmark baselines (taxis-{perf,e2e}.{release,debug}.baseline.json)
├── docs/                            # Technical specifications, quality-evidence.md & algorithmic survey
├── crates/                          # 10-Crate Kernel Matrix (L0 -> L3 unidirectional layering)
│   ├── fg-core/                     # L0: Multi-hash Oid, SM3/HMAC-SM3, std::arch runtime simd (crc32c/cmp/text/TeddyPrefilter), streaming_hash, TXPF v4 models
│   ├── fg-object/                   # L1: Git object binary codec (Blob / Tree / Commit / Tag) & borrowed views
│   ├── fg-index/                    # L1: InMemoryIndexTree, 64-bit IndexEntry/EntryStat, 4-bucket ignore_compiled, fs_enum_win, TXWC v2 sidecar
│   ├── fg-algorithms/               # L1: CcdIndex, revset_csr + RoaringBitmap Revset, AdvancedDiffEngine (+ optional wasm feature), FastCDC, SpacePlan, move-aware eloc_5d & 3-way merge
│   ├── fg-pools/                    # L2: Thread-local PageBufferPool, 16-shard scan-resistant ShardedSieveCache (sieve_ring) & lock-free morsel_pool
│   ├── fg-storage/                  # L2: ShardedSieveCache-backed OdbRouter/LooseOdb/PackFile, IDX/MIDX, CommitGraph, WAL, log_gc, Repack, TIPSE
│   ├── fg-native/                   # L2: TAXC v2 container, zero-deserialize FlatIndxView, ContainerFileLock::try_acquire, try_mutate_sections_atomic, strict TXPF v4 policy_vault
│   ├── fg-topology/                 # L3: 5-tier fractal refs, native_refs, lineage, blackboard leases, quarantine, audit rollup
│   ├── fg-transport/                # L3: Git Smart Protocol v2 (pkt-line) & 14-message local daemon IPC (incl. OS FSMonitor queries)
│   └── fg-gate/                     # L3: 3-layer 16-phase HookPipeline (hook_dispatch*), TKCV, audit_engine (Oxc/syn/secrets/taint), IKCE, credit & policy floor
├── src/                             # Unified Rust facade (lib.rs), benchmarks (bench/) & 104 CLI subcommands (bin/taxis)
├── ts/                              # TypeScript orchestration, LayerVFS adapter, quality validation & CLI helpers
├── scripts/                         # Cross-platform build (build-dist.ps1 -Variant all), parity & audit scripts (audit-taxis.{ps1,sh})
└── tests/                           # Deterministic Rust & TS suites (125 Rust test files + TS suites)
```

### Build Profiles, Editions & Compile-Time Feature Flags

- **Product edition (`crates/fg-core/src/constants/edition.rs`)**: Current binary builds as **`Edition::Engineering`** (`local_git_parity: true`, `network_transport: false`, `multi_repo_coordination: false`)—live `https://`/`ssh://`/`git://` remotes are explicitly refused while local-path remotes and Git Bundle v2 exchange work locally.
- **Default features** (`ast-gate`, `mimalloc`, `network`, `archive`): full CLI + AST experts + remote/clone commands + archive/TIPSE (`bench` is opt-in via `--features bench`; `fg-algorithms` also defines an opt-in `wasm` feature exposing `diff_packed_offsets` / `diff_to_json` with 0-byte impact on native builds).
- **Pure-local minimal build** (`--no-default-features`): strips `oxc_parser` AST gate, network commands, archive codecs, and `mimalloc` for minimal footprint.
- **Profiles**: `release` (speed-first: `opt-level = 3` + Fat LTO on kernel/CLI hot paths, `opt-level = "s"` on cold governance/JSON/AST crates) and `release-compact` (`opt-level = "z"` + `panic = "abort"` on root CLI while retaining `opt-level = 3` on core storage/crypto/diff crates).
- **Detailed Specifications**: See [`11-taxc-native-container-and-repo-layout.md`](docs/11-taxc-native-container-and-repo-layout.md) (TAXC v2 binary format & linked worktrees), [`12-cli-command-surface-daemon-ipc-and-protocols.md`](docs/12-cli-command-surface-daemon-ipc-and-protocols.md) (CLI command surface & daemon IPC), [`13-policy-vault-authority-and-promotion-security-model.md`](docs/13-policy-vault-authority-and-promotion-security-model.md) (strict `TXPF v4` policy vault, Ring 0 audit & HMAC-SM3 promotion security), [`14-materialized-ring-cache-and-ephemeral-overlay.md`](docs/14-materialized-ring-cache-and-ephemeral-overlay.md) (L1/L2/L3 caches, VFS & checkpoints), [`15-generalized-taxonomy-hooks-and-loose-object-model.md`](docs/15-generalized-taxonomy-hooks-and-loose-object-model.md) (dual-track taxonomy, 3-layer hooks & `log_gc`), [`16-large-tree-worktree-engine-and-fsmonitor.md`](docs/16-large-tree-worktree-engine-and-fsmonitor.md) (large-tree status engine, `TXWC` v2 & OS FSMonitor), [`17-dag-revset-sieve-cache-and-distribution-guide.md`](docs/17-dag-revset-sieve-cache-and-distribution-guide.md) (unified `CcdIndex`, CSR+`RoaringBitmap` Revset, 16-shard `ShardedSieveCache` & dual dist builds), [`18-developer-and-agent-operations-handbook.md`](docs/18-developer-and-agent-operations-handbook.md) (developer & agent operations handbook), and [`19-simd-kernels-advanced-diff-and-dod-architecture.md`](docs/19-simd-kernels-advanced-diff-and-dod-architecture.md) (SIMD primitives, `AdvancedDiffEngine`, `morsel_pool`, `FlatIndxView` & move-aware semantics).

---

## 3. Subsystem Boundary Matrix

| Module | Primary Responsibility | Strict Prohibition |
| :--- | :--- | :--- |
| `crates/fg-core/` | Multi-hash `Oid`, SM3/HMAC-SM3, pure-Rust `std::arch` `simd` (`crc32c`, `cmp`, `text`, `TeddyPrefilter`), `streaming_hash`, `HygieneProfile`, `CustomHookRegistry`, `LogRetentionPolicy`, error/domain models, core traits | Zero I/O or network calls (except stream-reader `streaming_hash` trait callers) |
| `crates/fg-object/` | Git object binary serialization, borrowed zero-copy views & canonical tree sort | Zero topology state machines or gate rules |
| `crates/fg-index/` | `InMemoryIndexTree`, 64-bit `IndexEntry`/`EntryStat`, `ConflictStageSlot`, `RepoConfig`, 4-bucket `ignore_compiled`, zero-dep Win32 `fs_enum`/`fs_enum_win`, `cache_tree`, `untracked_cache`, `worktree_cache` (`TXWC` v2) | Zero DIRC codec or upward service imports |
| `crates/fg-algorithms/` | `CcdIndex`, `revset_csr` + `RoaringBitmap` Revset, `AdvancedDiffEngine` (64/256-bit bit-parallel Myers + Histogram, inline edits, moved blocks, optional `wasm` feature), FastCDC, SpacePlan, Elias-Fano, move-aware 5D ELOC & 3-way merge | Zero transient heap allocations inside hot loops (`FGT-PRF-001`) |
| `crates/fg-pools/` | Thread-local `PageBufferPool`, 16-shard scan-resistant `ShardedSieveCache` (`sieve_ring`), `ByteLruCache` & lock-free atomic-cursor `morsel_pool` | Zero unbounded memory growth or policy logic |
| `crates/fg-storage/` | `ShardedSieveCache`-backed `LooseOdb`/`OdbRouter`/`PackFile`, `PackWindowReader`, IDX/MIDX, `CommitGraph`, `WalJournal`, `log_gc`, `RepackEngine`, TIPSE | Zero non-atomic in-place overwrites |
| `crates/fg-native/` | TAXC v2 container (`META`/`HEAD`/`REFS`/`INDX`/`CONF`/`OPLG`/`PROM`/`WKTR` + optional `IDMP`/`WKFL`), zero-deserialize `FlatIndxView`, `ContainerFileLock::try_acquire` & `try_mutate_sections_atomic`, strict `TXPF v4` `policy_vault`, `RepoLayout` | Zero Git directory-layout artifacts or wire-protocol parsing |
| `crates/fg-topology/` | 5-tier branch grammar, `DiskRefStore` (`native_refs.rs`), quarantine FSM, blackboard leases, telemetry chain & rollup | Zero cross-tier bypass merges |
| `crates/fg-transport/` | Smart Protocol v2 (`pkt-line`) & 14-message local framed IPC (incl. `QueryFsMonitorDirty` / `FsMonitorDirtyReply`) | Zero ref writes bypassing `pre-receive` gate |
| `crates/fg-gate/` | 3-layer 16-phase `HookPipeline` (`hook_dispatch*`), TKCV lexical verifier, `audit_engine` (Oxc/syn/secrets/shell taint), IKCE canary/adapter contract, Bayesian credit, `policy_floor` | Zero blocking external network calls |
| `src/bench/` | `TB-REGRESSION` micro-benchmarks (`19` metrics) & single-threaded E2E harness | Zero uncontrolled I/O jitter inside timed loops |
| `src/bin/` | `taxis` CLI entrypoint & `104` modular subcommands (`taxis_cmd/`), incl. `custom_hook_{runner,exec,proc}`, `daemon_fsmonitor*`, `status_sidecar*`, `status_walk_pool`, `diagnostics_log_gc`, `operation_structured`, `policy/{hygiene_actions,hook_actions,hook_parse}` | Zero reverse dependencies from `crates/*` |
| `ts/orchestration/` | Multi-card workspace scheduling & `evaluateBranchVariants` | Zero raw Git binary pack/unpack manipulation |

---

## 4. Extension Routing (`docs/DIRECTORY_SPEC.md`)

- **New Core Algorithm** $\to$ `crates/fg-algorithms/src/<domain>/`
- **New Wire/IPC Protocol** $\to$ `crates/fg-transport/src/<protocol>.rs`
- **New Gate Rule** $\to$ Fast static/AST checks in `crates/fg-gate/`; TS gate bridge checks in `ts/gate-bridge.ts`
- **New Storage Backend** $\to$ `crates/fg-storage/src/backends/`
- **New E2E Benchmark Dimension** $\to$ `src/bench/e2e/`
- **New CLI Subcommand** $\to$ `src/bin/taxis_cmd/<subcommand>.rs` (registered in `registry_{early,middle,late}.rs`)
