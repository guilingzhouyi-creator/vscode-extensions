---
name: docs-archive-governance
description: >-
  【触发：archive/stale/dead/README/link/specs】Maintain blueprints, archives & user READMEs with relative links and no slang.
---

# docs-archive-governance — Blueprints, Read-Only Archives & Link Hygiene

Governs `docs/agent-native-system-blueprint.md`, frozen archives (`archive/deliverables/`, `WebGames/docs/归档库/`), 4-stage dossiers, link hygiene, and user-facing doc isolation.

---

<!-- SKILL-LINKS:BEGIN -->
- **联动**：[rule-catalog-governance](../rule-catalog-governance/SKILL.md) → **本技能** → [batch-commit](../batch-commit/SKILL.md)（并行 `coding-craft`、`complexity-budget`、`constraint-driven-development`、`gate-governance`；Workspace Gates, Skills & Delivery（链上第 4 步））
- **专员**：原型 `workspace-meta`：`workspace-guardian`、`workspace-review`
<!-- SKILL-LINKS:END -->

## 1. Blueprint & Archive Governance

| Surface | Invariant |
|---|---|
| **Blueprint** (`docs/agent-native-system-blueprint.md`) | 4 pillars (Peer Cell Triad+HTN-B, Dual-Surface 3-Layer Diff, R1–R5 Distillation, Fractal Git Gate); verified contracts/Mermaid only — no debug notes, drafts, or sprint tags (`W1~W9`, `Pass 1..6`, `phase\d+`, `st\d+`) |
| **Archives** (`archive/deliverables/`, `WebGames/docs/归档库/`) | Read-only evidence: never mutate snippets/logs/conclusions; keep [archive-metadata-header.md](templates/archive-metadata-header.md) (`KALAR-DEV-YYYY-ST{NN}-{PPP}`, `PASS / LOCKED`) in first 20 lines |
| **4-Stage Dossier** | Only `阶段1_上下文分析与影响面评估.md`, `阶段2_架构拓扑与接口契约设计.md`, `阶段3_原子施工与分步实施路线.md`, `阶段4_全量验证与回归测试断言.md`; zero scratch files |

---

## 2. Link Hygiene, Metric Parity & Isolation

- **Relative Links (`DOC-LNK-001` / `HC-ABS-PATH`)**: Ban drive-letter prefixes, local file URI schemes, and absolute paths; use relative targets (e.g. [blueprint](../../../docs/agent-native-system-blueprint.md)) with live files & `#heading` anchors ([relative-link-hygiene.md](references/relative-link-hygiene.md)).
- **User Isolation & Style (`CMG-STY-001`~`004`)**: Strip internal jargon, sprint tags (`p[0-9]+`, `phase[0-9]+`, `st[0-9]+`, `temp`, `wip`; `WebGames` `fe_01`–`fe_17` exempt), and perfunctory/exaggerated/pejorative/meta-prose from `README.md`/`CHANGELOG.md`.
- **Metric Parity**: Sync `METRICS:BEGIN/END` via `sync-doc-metrics.js` and closure via `validate-metric-coverage.js`.

---

## 3. Verification

```powershell
bash scripts/sh/check-display-assets.sh && python WebGames/scripts/py/audit_docs.py
npm --prefix auto-refactor run validate-docs
node scripts/common/validate-doc-anchors.js && node scripts/common/validate-doc-reachability.js
node scripts/common/sync-doc-metrics.js --check && node scripts/common/validate-metric-coverage.js
```
