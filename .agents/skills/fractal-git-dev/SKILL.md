---
name: fractal-git-dev
description: >-
  【触发：build/hash/skew/panic/taxis/CAS/Oid/Pack】Govern fractal-git 10-crate topology, multi-hash Oid, PackWindowReader, CCD v2 poset merge, and taxis subcommands.
---

# fractal-git-dev — Taxis (`fractal-git`) 10-Crate Kernel & Plumbing

Governs `fractal-git/` 10-crate topology, multi-hash `Oid` (`Sha1`/`Sha256`/`Sm3`), TAXC v2 native container (`.taxis/repo.txc`), windowed `PackFile`, Git binary data-protocol parity (`96` CLI subcommands), CCD v2, `fg-pools`, and <!-- METRICS:BEGIN rule-fractal-git -->**37 条规则**<!-- METRICS:END rule-fractal-git --> (`FGT-*`).

> See [rust-engineering](../rust-engineering/SKILL.md) for Rust invariants and [taxis-daemon-and-agent-control](../taxis-daemon-and-agent-control/SKILL.md) for daemon IPC, N-API, leases, quarantine, `FGT-MSG-*`, and TS UI.

<!-- SKILL-LINKS:BEGIN -->
## 联动技能

> 生成自 `scripts/common/skill-registry.json`，禁止手改；完整联动卡片见 `docs/skill-catalog.md`。

- **链路**：— → **本技能** → [taxis-daemon-and-agent-control](../taxis-daemon-and-agent-control/SKILL.md)；并行支援 `algorithmic-operator-engineering`、`coding-craft`、`complexity-budget`、`constraint-driven-development`。
- **领域**：Fractal-Git Kernel（领域入口）
- **协作专员**：原型 `git-kernel`：`fg-construct`、`fg-review`、`fg-refactor`、`fg-explore`
- **何时联动**：Add or update taxis CLI subcommands and plumbing → `fractal-git-dev` + `rust-engineering` + `test-benchmark-engineering`；taxis binary output differs byte-for-byte from git → `fractal-git-dev` + `taxis-daemon-and-agent-control` + `algorithmic-operator-engineering`
<!-- SKILL-LINKS:END -->

## 1. Ten-Crate Unidirectional Topology (`FGT-TOP-001` / `FGT-DEP-001`)

Guarded by `taxis audit kernel --topology`:

| Layer | Crates | Scope | Allowed Deps |
| :--- | :--- | :--- | :--- |
| **L0** | `fg-core` | `Oid`, `thiserror`, `constants/`, Type-State, SM3 / `hmac_sm3` (`fg-core::crypto`) | None |
| **L1** | `fg-object`, `fg-pools` | Borrowed zero-copy Blob/Tree/Commit/Tag codec; thread-local `PageBufferPool` & byte-budgeted `ByteLruCache` | `fg-core` |
| **L2** | `fg-index`, `fg-storage`, `fg-algorithms`, `fg-native` | `InMemoryIndexTree` & `RepoConfig` (no DIRC); Loose/Pack/TIPSE/WAL; SWAR diff, FastCDC, Bloom, CCD v2, `eloc_5d`; TAXC v2 container (`8` mandatory + `1` optional tags) & `ContainerFileLock` | `fg-core`, `fg-object`, `fg-pools` |
| **L3** | `fg-topology`, `fg-transport`, `fg-gate` | 5-tier `refs/fractal/*`, `native_refs`, leases & quarantine; Smart v2 & framed IPC; TKCV static checks, `audit_engine`, IKCE & diff bounds (`FGT-GAT-001`) | L0–L2 |

## 2. Core Kernel Invariants (`FGT-*`)

1. **Git Data-Protocol Parity & `Oid` (`FGT-ALG-001` / `FGT-OBJ-001` / `FGT-IDX-001`)**: Variable `Sha1(20)`/`Sha256(32)`/`Sm3(32)` with zero `unsafe` casts; `<type> <size>\0` and `Tree` trailing-`/` sort must match system `git` across 57 parity vectors (`validate-git-parity.js --require-git --require-taxis`). Native `.taxis/` repos must contain zero `.git`/`HEAD`/`refs`/`index`/`config`/`hooks` layout files (`git-export`/`git-import`/DIRC removed).
2. **Pack, Container Locking & CCD v2 (`FGT-LCK-001` / `FGT-CAS-001` / `FGT-TRN-001` / `FGT-STO-001`)**: `PackWindowReader` with `checked_add` (never full-file loads); in-memory `InMemoryIndexTree` assembly + atomic `.taxis/objects/` writes, with multi-process `repo.txc` mutations serialized via `ContainerFileLock` (`repo.txc.lock`); `Path::components` traversal guards; CCD v2 negative cutoff & `ThreeWayMerge` (`FGT-COR-001`).
3. **Zero Loop Alloc, Facades & `// SAFETY:` (`FGT-PRF-001` / `FGT-FAC-001` / `FGT-SAF-001`)**: Reuse `fg-pools` (`PageBufferPool`, reject oversized keys in `ByteLruCache::insert`); `lib.rs` $\ge 15$ ELOC; 3-part `// SAFETY:` proofs.
4. **CLI (`96` Cmds) & Telemetry (`FGT-AUD-001` / `FGT-PYR-001` / `FGT-IMPACT-001`)**: Support `switch -c/-C/--detach/--orphan`, `commit --amend/--signoff`, `branch -a`, `cherry-pick --abort`, multi-slot `stash`; retired legacy commands fail closed (`test_native_purification_invariants.rs`); `OnceLock` templates in `cli_harness.rs`; clean fallback in `impact-slice-map.js`.

## 3. Verification & JIT Assets

```powershell
cargo run --manifest-path fractal-git/Cargo.toml --bin taxis -- audit kernel --topology --boundary --project-root fractal-git && node fractal-git/scripts/common/validate-git-parity.js --require-git --build-taxis --require-taxis
cargo clippy --manifest-path fractal-git/Cargo.toml --all-targets -- -D warnings && cargo test --workspace --manifest-path fractal-git/Cargo.toml
pwsh -File fractal-git/scripts/ps1/audit-taxis.ps1
```

- [crate-topology-and-plumbing-protocol.md](references/crate-topology-and-plumbing-protocol.md): 10-crate boundaries, `Oid`/Plumbing frames, windowed pack & CCD v2 poset math.
- [cell_cas_transaction_skeleton.rs](templates/cell_cas_transaction_skeleton.rs): Lock-free CAS promotion, epoch ABA guard & atomic rollback scaffold.
