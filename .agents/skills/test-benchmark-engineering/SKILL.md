---
name: test-benchmark-engineering
description: >-
  【触发：test/bench/flaky/debug/TDD/SSCCE】Red-green TDD, deterministic clocks/PRNG, SSCCE repro, stop-after-2 & ratchets.
---

# test-benchmark-engineering — TDD, Deterministic Isolation & Ratchets

Enforces **Red-Green-Refactor**, **clock/PRNG/sandbox isolation**, **suite registration (`TST-ORC-001`)**, and **latency ratchets (`TB-REGRESSION`)**.

---

<!-- SKILL-LINKS:BEGIN -->
- **联动**：[algorithmic-operator-engineering](../algorithmic-operator-engineering/SKILL.md)、[telemetry-statistical-modeling](../telemetry-statistical-modeling/SKILL.md)、[interaction-design-physics](../interaction-design-physics/SKILL.md) → **本技能** → [batch-commit](../batch-commit/SKILL.md)（并行 `coding-craft`、`complexity-budget`、`constraint-driven-development`、`spec-driven-development`；Fractal-Git Kernel（链上第 6 步）；另 1 个领域支援；余 3 链见 docs/skill-catalog.md）
- **专员**：原型 `git-kernel`：`fg-construct`、`fg-explore`
<!-- SKILL-LINKS:END -->

## 1. Red-Green-Refactor & Deterministic Isolation

`1. RED (failing test) -> 2. GREEN (minimal fix) -> 3. REFACTOR (flatten & pass)`

| Dimension | Contract | Prevented Failure & Rule |
|---|---|---|
| **Clock** | `withFixedNow` / injected `Clock` | `Date.now()` drift (`TST-DEN-001`) |
| **PRNG** | Fixed Mulberry32 / `DeterministicRNG` | `Math.random()` flakes (`TST-DEN-001`) |
| **Zero Sleep** | Condition waits + in-memory stubs | `setTimeout(100)` races & I/O coupling |
| **Cleanup & Drain** | `os.tmpdir()` + `try/finally` + `rmSyncWithRetry` (`auto-refactor/scripts/lib/resilient-fs-cleanup.ts`) + `pump()/flush()` | Windows `EPERM`/`EBUSY` locks & hung dispatchers |
| **Assertions** | Ban `it.skip` & tautologies | Skips (`TST-SKP-001`), `toBeTruthy()` (`TST-TAU-001`) |

---

## 2. Suite Closure (`TST-ORC-001`) & Ratchets (`TB-REGRESSION`)

| Project | Suite Registration & Runner |
|---|---|
| `auto-refactor` | `tests/unit/**/*.test.ts` (`suite-filters.ts`) & compiled `scripts/dist/*.js` in `scripts/common/suite-registry.ts` (<!-- METRICS:BEGIN test-suite-count -->**12 套**<!-- METRICS:END test-suite-count --> suites; `validate-suite-manifest.ts`) |
| `workspace-timing` | <!-- METRICS:BEGIN ws-test-case-count -->**246 项**<!-- METRICS:END ws-test-case-count --> cases in `src/test/` via `npm run test:fast` & `npm run review` |
| `WebGames` | `TestCase` in `tests/unit/{domains,frontend,infrastructure}/` + `config/infrastructure/domains.json` + `tests/test_registry.gd` (<!-- METRICS:BEGIN wg-test-suite-count -->**158 套**<!-- METRICS:END wg-test-suite-count --> suites) |
| `fractal-git` | Kernel & E2E suites in `Cargo.toml` & `audit-taxis.ps1` |

- **Latency Ratchet (`TB-REGRESSION`)**: $\le 10\text{ms}$/unit; suite $\le 1.15 \times \text{Baseline}$; dump last 50 log lines on timeout.
- **SSCCE & Rule-of-Two**: Isolate crashes with a $\le 30$-line SSCCE; after **2 consecutive failed fixes** (or state cycle $k \le 16$), stop guessing, revert speculative edits, and emit an RCA.

---

## 3. Verification & Assets

```bash
cd auto-refactor && npm test && npm run hotpath-bench
cd workspace-timing && npm run test:fast
pwsh -File fractal-git/scripts/ps1/audit-taxis.ps1
```

- [deterministic-test-isolation.md](references/deterministic-test-isolation.md) / [software-failure-modes.md](references/software-failure-modes.md): Clock/PRNG stubs, `TB-REGRESSION` & failure/SSCCE patterns.
- [deterministic-unit-test.ts](templates/deterministic-unit-test.ts) / [benchmark-suite-skeleton.ts](templates/benchmark-suite-skeleton.ts) / [root-cause-analysis-template.md](templates/root-cause-analysis-template.md): Test, benchmark & RCA templates.
