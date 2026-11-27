---
name: batch-commit
description: >-
  【触发：commit/stage/reject/pack/release/vsix】6-layer atomic commits, 5D bounds, VSIX -HotSync, semver & changelogs.
---

# batch-commit — Six-Layer Topological Atomic Commit & Pre-Flight Gate Workflow

Governs bottom-up 6-layer topological commit batching, parallel session isolation, weighted ELOC differential clamping, structured commit message authoring, 6-class forbidden term interception, and offline gate pre-flight verification.

---

<!-- SKILL-LINKS:BEGIN -->
- **联动**：[test-benchmark-engineering](../test-benchmark-engineering/SKILL.md)、[docs-archive-governance](../docs-archive-governance/SKILL.md) → **本技能** → [constraint-driven-development](../constraint-driven-development/SKILL.md)（并行 `coding-craft`、`complexity-budget`、`gate-governance`、`algorithmic-operator-engineering`；VS Code Timing Extension（链上第 5 步）；余 1 链见 docs/skill-catalog.md）
- **专员**：原型 `vs-extension`：`wt-construct`、`wt-review`
<!-- SKILL-LINKS:END -->

## 1. Bottom-Up Six-Layer Commit Topology

Split multi-file ($> 15$) or cross-layer edits into self-contained commits ordered L1 $\to$ L6:
**L1 Contracts/Storage** $\to$ **L2 Infra/Operators** $\to$ **L3 Config/Rules** $\to$ **L4 Domain/Views** $\to$ **L5 Quality/Tests** $\to$ **L6 Docs/Archives** (`docs`).
Commit production+tests (**Code Beat**) before audit snapshots (**Telemetry Beat**), emitting `mark_chapter` checkpoints after major layers.

---

## 2. Four-Step S-P-C-V Execution Loop

### Step 1: Staging, Session Mutex & Differential Bounds (`git add <files>`)
1. **Whitelist & Mutex**: Ban `git add .`, `git add -A`, `git checkout -- .`, `git restore .`, `git clean -fd`, `git reset --hard`. Stage only current-batch Path-Jail files (`git add a.ts b.ts`); leave external dirty files in `git status -s` untouched.
2. **Weighted ELOC Bounds (`FGT-GAT-001`, SSOT: `scripts/common/diff-bounds-contract.json`)**:
   - **Micro**: Source add new $\le 240$, existing $\le 180$, refactor-witness $\le 260$; test add new $\le 360$, existing $\le 260$, refactor-witness $\le 380$; del plain $\le 120$, witnessed $\le 360$; substantive floor/target `0.45/0.60`, $\text{TSPR}\ge 0.40$.
   - **Macro**: Pure growth add $\le 540$, cross-file refactor add $\le 720$ (`crossFileRefactorMinDelEloc=30`, `crossFileRefactorDelRatio=0.6`), test weight `0.5x`, del $\le 360$, turnover $\ge \Theta_{\text{admission}}\in [3.0, 25.0]$ (`.taxis/telemetry/admission_ledger.ndjson`).
   - **Overflow**: Fix `FILE_ADD_OVERFLOW` / `BATCH_ADD_OVERFLOW` by extracting cohesive submodules ($240$ source / $360$ test ceiling) or splitting commits ([5d-eloc-differential-clamping-guide.md](references/5d-eloc-differential-clamping-guide.md)).

### Step 2: Author Message & Pre-Flight (`commit-msg-gate`)
1. **Header & Body**: `<type>(<scope>): <imperative summary>` (`feat|fix|refactor|docs|test|chore|style|perf|ci|build`; $15\text{–}80$ chars, subject $10\text{–}70$, ASCII `): `, no `.`, BOM, or emoji). First section `[Project]` (`CMG-PRJ-001`: `workspace-timing | auto-refactor | WebGames | fractal-git | governance`), `[Why]` ($\ge 15$), `[Verification]` ($\ge 12$, qualitative only), plus `[Added]`/`[Fixed]` ($\ge 12$)/`[Changed]`/`[Breaking Changes]`; `- ` bullets $\ge 8$, body $\ge 30$ chars.
2. **Forbidden Styles (`CMG-STY-001`~`008` & `RCFG-RULE-DRIFT`)**:

| Rule ID | Category | Blocked Examples | Requirement |
| :--- | :--- | :--- | :--- |
| `CMG-STY-001` | Sprint / Wip | `wip`, `temp`, `tmp`, `phase2`, `sprint 3`, `st7`, `w3`, `pass 2` | Exact technical scope & invariants |
| `CMG-STY-002` | Exaggeration | `100%`, `perfect`, `ultimate`, `industrial-grade` | Concrete mechanisms & edge cases |
| `CMG-STY-003` | Pejorative | `useless code`, `broken beyond repair` | Objective technical root cause |
| `CMG-STY-004` | Meta-Prose | Notes on prose tone or removing hype | Describe code/doc changes directly |
| `CMG-STY-005` | Log Dump | `exit code 0`, `returned 0`, `all checks green` | Falsifiable behavioral assertions |
| `CMG-STY-006` | Raw Counts | `146 tests passed`, `50.8s`, `419 files`, `98%` | Zero digits/% in `[Verification]` |

   - Enforce `CMG-STY-008` (no `I`/`we`/`my`/`our`; `"disk read/write"`, not `I/O`) and `RCFG-RULE-DRIFT` (`scripts/common/rule-catalog.json`). Run `pwsh -File scripts/ps1/commit-msg-gate.ps1 "$dir\commit_batch_N.txt"`.

### Step 3: Hygiene, Release & Commit (`pre-commit-gate` $\to$ `git commit`)
Run `pwsh -File scripts/ps1/pre-commit-gate.ps1` headlessly (`GUARD-AST-001`), commit via `git commit -F "$dir\commit_batch_N.txt"` (never `--no-verify`), then `pwsh -File scripts/ps1/audit-all.ps1`. Keep `CHANGELOG.md`/`README.md` jargon-free (`DOC-RD-001`/`DOC-CL-001`); for extension releases run `version-bump.sh` + `package.ps1 -HotSync` (`Repair-ExtensionRegistry`).

---

## 3. Templates & Reference Guides

- [commit-template-standard.txt](templates/commit-template-standard.txt) / [package-release-runbook.md](templates/package-release-runbook.md): Structured commit, Keep-a-Changelog & release checklist templates.
- [forbidden-terms-guide.md](references/forbidden-terms-guide.md): Forbidden vocabulary & qualitative assertion guide.
- [5d-eloc-differential-clamping-guide.md](references/5d-eloc-differential-clamping-guide.md) / [extension-registry-repair.md](references/extension-registry-repair.md): Weighted ELOC clamping, ghost-entry repair & jargon translation.
