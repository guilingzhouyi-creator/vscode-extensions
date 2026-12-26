# AGENTS.md — Workspace Governance Hub

> Generalized strict invariants & single-entrypoint routing. Load the domain `SKILL.md` before editing ([skill-catalog.md](docs/skill-catalog.md)).

## 1. Generalized Strict Invariants

- **Hygiene & Paths** (*路径与引用* · *注释契约*): UTF-8 no BOM, single EOF newline (`.ps1` CRLF, others LF), spaces only (TS 4, else 2), `kebab-case` (`WebGames` `snake_case`), 6-field JSDoc; ban drive letters, absolute paths, and `file` scheme URIs in repo files; renames close CI, archetypes, [rule-catalog.json](scripts/common/rule-catalog.json), `docs/`, and `audit-all`.
- **Complexity & Facades** (*复杂度与体积密度*): $\text{CC}\le 15$, $\text{Depth}\le 4$, $\text{Noise}\le 4.0$, $\text{ELOC}\le 900$, $\text{LOC}\le 1400$, $\text{POR}\le 0.60$; facade $\text{ELOC}\ge 15$ (zero $\le 3$-line trampolines); pack $\ge 4$ args; zero loop heap allocs or hot `*Sync` I/O.
- **Rust Contract**: Type-State + `thiserror`, zero prod `unwrap`/`panic!`, 3/4-part `// SAFETY:`, Clippy `-D warnings`.
- **Shell Parity & Taint**: Single surface via [linux-parity.ps1](scripts/ps1/lib/linux-parity.ps1) ([linux-command-surface.md](.agents/skills/gate-governance/references/linux-command-surface.md)); enforce alias precedence (`别名优先级`: `别名 > 函数 > Cmdlet > 外部命令`), map `2>/dev/null` $\to$ `2>$null`, drop read-only aliases (`-Force`), probe `true.exe` (`$env:LINUX_PARITY_GNU_ROOT`), ban `[Parameter()]` in wrappers, prefix-guard deletes (`GUARD-DESTR-001`) & auto-vars (`GUARD-VAR-001`).
- **Thresholds & Honest Delivery** (*阈值与技术债* · *交付完整性*): Zero score padding (`BLOCK_GAMING_DETECTED`); never lower gate baselines, skip assertions, or use `--no-verify`; reserve 1 vCPU core; zero unregistered rule IDs; never touch external dirty files (`restore .`/`clean -fd` banned).

## 2. Domain Routing Matrix

| Domain | Scope / Scale Anchor | Entry Skill & SSOT | Verification |
| :--- | :--- | :--- | :--- |
| **Commits & Release** | Valid `[Project]`, atomic layers, `5D` bounds, user-facing docs | [batch-commit](.agents/skills/batch-commit/SKILL.md) | `pwsh -File scripts/ps1/commit-msg-gate.ps1 <msg>` |
| **Gates & Security** | Isolated cwd, `pre-commit` / Tier 1.5 / Tier 2, taint guards | [gate-governance](.agents/skills/gate-governance/SKILL.md) · [scripts/README.md](scripts/README.md) | `pwsh -File scripts/ps1/pre-commit-gate.ps1` |
| **Code Craft & Tests** | Names, types, deterministic TDD, stop-after-2, facade checks | [coding-craft](.agents/skills/coding-craft/SKILL.md) · [test-benchmark-engineering](.agents/skills/test-benchmark-engineering/SKILL.md) · [complexity-budget](.agents/skills/complexity-budget/SKILL.md) · [facade-discipline](.agents/skills/facade-discipline/SKILL.md) · [telemetry-statistical-modeling](.agents/skills/telemetry-statistical-modeling/SKILL.md) | `node scripts/common/evaluate-eloc-budget.js` |
| **Rules & Skills** (*规则元治理* · *技能集与同构治理*) | SSOT <!-- METRICS:BEGIN rule-total -->**549 条规则**<!-- METRICS:END rule-total -->; metrics (`GUARD-DOC-001`); 4-part layout & export parity | [rule-catalog-governance](.agents/skills/rule-catalog-governance/SKILL.md) · [skill-governance](.agents/skills/skill-governance/SKILL.md) · [rule-catalog.json](scripts/common/rule-catalog.json) | `node scripts/common/validate-skills.js` · `sync-doc-metrics.js --check` |
| **SubAgents & Audit** (*SubAgent 调度* / *SubAgent 泛化调度* · *全工作区统一审查*) | `Model: "inherit"`; <!-- METRICS:BEGIN subagent-archetype-count -->**5 个**<!-- METRICS:END subagent-archetype-count --> × 4 postures = <!-- METRICS:BEGIN subagent-preset-count -->**10 条**<!-- METRICS:END subagent-preset-count -->; <!-- METRICS:BEGIN pillar-count -->**6 大支柱**<!-- METRICS:END pillar-count -->; AAS v1.0 | [subagent-orchestration](.agents/skills/subagent-orchestration/SKILL.md) · [subagent-catalog.json](.agents/subagents/subagent-catalog.json) · [ten-dimensions-contract.json](scripts/common/ten-dimensions-contract.json) | `pwsh -File scripts/ps1/audit-all.ps1` · `git status -s` |
| **`workspace-timing/`** | VS Code extension decoupled pipeline, durable storage & `zh-CN`/`en` UI | [workspace-timing-dev](.agents/skills/workspace-timing-dev/SKILL.md) · [README](workspace-timing/README.md) | `cd workspace-timing && npm run test:fast` |
| **`auto-refactor/`** | <!-- METRICS:BEGIN analyzer-count -->**32 个**<!-- METRICS:END analyzer-count --> experts, <!-- METRICS:BEGIN rule-auto-refactor -->**377 条规则**<!-- METRICS:END rule-auto-refactor -->; Rust/TS parity | [auto-refactor-dev](.agents/skills/auto-refactor-dev/SKILL.md) · [sparse-moe-and-ast-routing](.agents/skills/sparse-moe-and-ast-routing/SKILL.md) · [DOCS.md](auto-refactor/DOCS.md) | `cd auto-refactor && npm test` |
| **`WebGames/`** | Godot GDScript pure logic, `GameConfig` SSOT & `ADV-PRF-002` | [webgames-workflow](.agents/skills/webgames-workflow/SKILL.md) · [docs/README.md](WebGames/docs/README.md) · [SPECIFICATION.md](WebGames/mod_sdk/docs/SPECIFICATION.md) | `cd WebGames && pwsh scripts/ps1/audit-all.ps1` |
| **`fractal-git/`** | Multi-crate Git kernel, binary parity & Taxis daemon/leases | [fractal-git-dev](.agents/skills/fractal-git-dev/SKILL.md) · [taxis-daemon-and-agent-control](.agents/skills/taxis-daemon-and-agent-control/SKILL.md) · [rust-engineering](.agents/skills/rust-engineering/SKILL.md) · [README](fractal-git/README.md) | `pwsh -File fractal-git/scripts/ps1/audit-taxis.ps1` |

## 3. Loop

`Clarify & git status -s` (dehydrate at 75%) $\to$ `Load Skill & exclusive Path Jail` $\to$ `Stage explicit paths` $\to$ `Verify via audit-all.ps1 & domain tests`.
