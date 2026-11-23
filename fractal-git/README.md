# Fractal Git (`fractal-git` / Taxis) — Agent-Native Version Control Kernel

> **Module**: `fractal-git` (Workspace Core Subsystem #4)
> **Mission**: Provide a self-contained, 10-crate pure-Rust version control kernel designed for multi-agent workflows—combining a single-file binary repository container (`.taxis/repo.txc`), Git binary data-protocol compatibility, in-memory tree assembly, TIPSE low-disk storage primitives, and in-kernel quality/policy gating.
> **Directory & Extension Contract**: [`docs/DIRECTORY_SPEC.md`](docs/DIRECTORY_SPEC.md) · **Docs Index**: [`docs/README.md`](docs/README.md)

---

## 1. Core Architectural Invariants & Boundaries

1. **Native `.taxis/` Layout vs. Git Data-Protocol Boundary**:
   - **Native on-disk layout**: Repositories initialized or cloned by `taxis` store metadata in a single CRC32C-verified binary container (`.taxis/repo.txc`, TAXC v2) plus `.taxis/objects/`, `.taxis/journal/`, and `.taxis-policy.{txp,seal}`. Native repositories contain **zero** `.git`, `HEAD`, `refs/`, `index` (DIRC), `config` (INI), `hooks/`, `logs/`, or `worktrees/` files.
   - **Strict data-protocol compatibility**: Git compatibility is enforced **exclusively at the binary data-protocol layer** (`blob`/`tree`/`commit`/`tag` framing verified across 57 differential vectors against system `git`, Packfile v2, IDX v2, MIDX, OFS/REF Delta, Git Bundle v2, `CGPH` commit-graph, and Smart Protocol v2 `pkt-line`). `git-export`, `git-import`, `--git-compat`, and DIRC codecs are permanently removed; exchange with external Git repositories occurs via standard `bundle` or Smart Protocol `fetch`/`push`.
2. **Concurrency & Locking Model (`FGT-LCK-001`)**:
   - **In-memory staging (`fg-index::InMemoryIndexTree`)** and **immutable CAS object writes (`.taxis/objects/`)** allow independent tree assembly without `.git/index.lock` contention.
   - **On-disk metadata persistence** serializes multi-process container mutations via an exclusive lockfile (`ContainerFileLock` at `.taxis/repo.txc.lock`) paired with atomic temp-write + rename (`write_atomic_with_lock`). Taxis is therefore lock-decoupled in memory and on immutable objects, while using coarse-grained atomic file locking for container consistency.
3. **In-Kernel Static Checks, Evidence Contracts & Quarantine (`fg-gate`)**:
   - **TKCV (`KernelAstVerifier`)**: Fast in-memory lexical/structural static heuristic scanner (Path Jail confinement, loop allocation pattern scan, paired handle warning, parameter count convergence, destructive delete guards), complemented by multi-language AST/rule analyzers (`audit_engine/`, using `oxc_parser` for JS/TS and language experts for Rust/Python/Shell/GDScript). It is a deterministic static checker, not a formal theorem prover.
   - **IKCE (`KernelCanaryEngine`)**: Static mutation-candidate generator and tautological assertion detector (`assert!(true)`, `assert_eq!(x, x)`). Computing an actual kill rate ($K \ge 60\%$ default) requires an external `MutationRunner` execution adapter; without measured execution evidence it explicitly reports `unmeasured` and fails closed under policies requiring measured trials.
   - **Quality Evidence v1**: RFC 8785 canonical JSON + SM3 / HMAC-SM3 signed receipts (`docs/quality-evidence.md`). Rejected or unapproved changes can be preserved as patches under `.taxis/quarantine/`.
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
│   ├── fg-core/                     # L0: Multi-hash Oid (SHA-1/SHA-256/SM3), SM3/HMAC-SM3, models, traits
│   ├── fg-object/                   # L1: Git object binary codec (Blob / Tree / Commit / Tag) & borrowed views
│   ├── fg-index/                    # L1: InMemoryIndexTree, IndexEntry, ConflictStageSlot, RepoConfig, Ignore/Attrs
│   ├── fg-algorithms/               # L1: CCD v2, 256-bit PathBloom, SWAR/Myers/Histogram diff, FastCDC, SpacePlan, 3-way merge
│   ├── fg-pools/                    # L2: Thread-local PageBufferPool (3 size classes) & byte-budgeted ByteLruCache
│   ├── fg-storage/                  # L2: LooseOdb, PackFile/WindowReader, IDX/MIDX, CommitGraph, WAL, Repack, TIPSE
│   ├── fg-native/                   # L2: TAXC v2 container (8 mandatory + 1 optional tags), ContainerFileLock, policy vault
│   ├── fg-topology/                 # L3: 5-tier fractal refs, native_refs, lineage, blackboard leases, quarantine, audit rollup
│   ├── fg-transport/                # L3: Git Smart Protocol v2 (pkt-line) & length-prefixed local daemon IPC
│   └── fg-gate/                     # L3: TKCV static verifier, audit_engine AST experts, IKCE canary, credit & policy floor
├── src/                             # Unified Rust facade (lib.rs), benchmarks (bench/) & CLI (bin/taxis)
├── ts/                              # TypeScript orchestration, LayerVFS adapter, quality validation & CLI helpers
├── scripts/                         # Cross-platform build, parity & audit scripts (audit-taxis.{ps1,sh})
└── tests/                           # Deterministic Rust & TS suites (1,439 Rust + 79 TS = 1,518 tests)
```

### Build Profiles, Editions & Compile-Time Feature Flags

- **Product edition (`crates/fg-core/src/constants/edition.rs`)**: Current binary builds as **`Edition::Engineering`** (`local_git_parity: true`, `network_transport: false`, `multi_repo_coordination: false`)—live `https://`/`ssh://`/`git://` remotes are explicitly refused while local-path remotes and Git Bundle v2 exchange work locally.
- **Default features** (`bench`, `ast-gate`, `mimalloc`, `network`, `archive`): full CLI + AST experts + remote/clone commands + archive/TIPSE + benchmark harness.
- **Pure-local minimal build** (`--no-default-features`): strips benchmark harness, `oxc_parser` AST gate, network commands, archive codecs, and `mimalloc` for minimal footprint.
- **Profiles**: `release` (speed-first: `opt-level = 3` + Fat LTO on kernel/CLI hot paths, `opt-level = "s"` on cold governance/JSON/AST crates) and `release-compact` (`opt-level = "s"` + `panic = "abort"` on root CLI while retaining `opt-level = 3` on core storage/crypto/diff crates).
- **Detailed Specifications**: See [`11-taxc-native-container-and-repo-layout.md`](docs/11-taxc-native-container-and-repo-layout.md) (TAXC v2 binary format), [`12-cli-command-surface-daemon-ipc-and-protocols.md`](docs/12-cli-command-surface-daemon-ipc-and-protocols.md) (96 CLI commands & daemon IPC), and [`13-policy-vault-authority-and-promotion-security-model.md`](docs/13-policy-vault-authority-and-promotion-security-model.md) (policy vault & HMAC-SM3 promotion security).

---

## 3. Subsystem Boundary Matrix

| Module | Primary Responsibility | Strict Prohibition |
| :--- | :--- | :--- |
| `crates/fg-core/` | Multi-hash `Oid`, SM3/HMAC-SM3, error/domain models, core traits | Zero I/O or network calls |
| `crates/fg-object/` | Git object binary serialization, borrowed zero-copy views & canonical tree sort | Zero topology state machines or gate rules |
| `crates/fg-index/` | `InMemoryIndexTree`, `IndexEntry`, `ConflictStageSlot`, `RepoConfig`, `IgnoreMatcher`, `Attributes` | Zero DIRC codec or upward service imports |
| `crates/fg-algorithms/` | CCD v2, SWAR/Myers/Histogram diff, FastCDC, SpacePlan, Elias-Fano, 3-way merge | Zero transient heap allocations inside hot loops (`FGT-PRF-001`) |
| `crates/fg-pools/` | Thread-local `PageBufferPool` & byte-budgeted `ByteLruCache` | Zero unbounded memory growth or policy logic |
| `crates/fg-storage/` | `LooseOdb`, `PackWindowReader`, IDX/MIDX, `OdbRouter`, `CommitGraph`, `WalJournal`, `RepackEngine`, TIPSE | Zero non-atomic in-place overwrites |
| `crates/fg-native/` | TAXC v2 container (`META`/`HEAD`/`REFS`/`INDX`/`CONF`/`OPLG`/`PROM`/`WKTR` + optional `IDMP`), `ContainerFileLock`, `policy_vault`, `RepoLayout` | Zero Git directory-layout artifacts or wire-protocol parsing |
| `crates/fg-topology/` | 5-tier branch grammar, `DiskRefStore` (`native_refs.rs`), quarantine FSM, blackboard leases, telemetry chain & rollup | Zero cross-tier bypass merges |
| `crates/fg-transport/` | Smart Protocol v2 (`pkt-line`) & local framed IPC | Zero ref writes bypassing `pre-receive` gate |
| `crates/fg-gate/` | TKCV static verifier, `audit_engine` experts, IKCE canary/adapter contract, Bayesian credit, `policy_floor` | Zero blocking external network calls |
| `src/bench/` | `TB-REGRESSION` micro-benchmarks (`19` metrics) & single-threaded E2E harness | Zero uncontrolled I/O jitter inside timed loops |
| `src/bin/` | `taxis` CLI entrypoint & `96` modular subcommands (`taxis_cmd/`) | Zero reverse dependencies from `crates/*` |
| `ts/orchestration/` | Multi-card workspace scheduling & `evaluateBranchVariants` | Zero raw Git binary pack/unpack manipulation |

---

## 4. Extension Routing (`docs/DIRECTORY_SPEC.md`)

- **New Core Algorithm** $\to$ `crates/fg-algorithms/src/<domain>/`
- **New Wire/IPC Protocol** $\to$ `crates/fg-transport/src/<protocol>.rs`
- **New Gate Rule** $\to$ Fast static/AST checks in `crates/fg-gate/`; TS gate bridge checks in `ts/gate-bridge.ts`
- **New Storage Backend** $\to$ `crates/fg-storage/src/backends/`
- **New E2E Benchmark Dimension** $\to$ `src/bench/e2e/`
- **New CLI Subcommand** $\to$ `src/bin/taxis_cmd/<subcommand>.rs` (registered in `registry_{early,middle,late}.rs`)
