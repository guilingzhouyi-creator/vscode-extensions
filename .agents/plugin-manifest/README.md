# Workspace Governance & Engineering Suite (`workspace-governance`)

Lean runtime plugin bundle consolidating <!-- METRICS:BEGIN subagent-preset-count -->**10 条**<!-- METRICS:END subagent-preset-count --> SubAgent presets (`agents/*.md`) and the DSH governance mode family. Root `AGENTS.md` and <!-- METRICS:BEGIN skill-count -->**24 项**<!-- METRICS:END skill-count --> `.agents/skills/` stay outside this runtime folder to prevent duplicate context injection; full distributable bundles mirror to `.agents/plugin-packages/workspace-governance/`.

---

## 1. Bundle Layout

```
.agents/plugins/workspace-governance/   # Lean runtime plugin (no duplicate rules/skills or idle MCPs)
├── plugin.json                         # Bundle metadata & activation manifest
├── README.md                           # Bundle architecture & lifecycle guide
├── mcp_config.json                     # Empty by default (add MCPs on demand)
├── assets/logo.svg                     # Vector badge (128x128)
└── agents/*.md                         # Orthogonal (Archetype x Posture) SubAgent presets
```

Full export parity (including `rules/AGENTS.md` and `skills/*/SKILL.md`) mirrors to `.agents/plugin-packages/workspace-governance/` via `sync-skills.js` and is verified by `validate-skills.js`.

---

## 2. DSH & Verification

Sinks `AGENTS.md` Path Jail constraints into [`../../dsh/bundle/`](../../dsh/bundle/) & [`.agents/dsh/README.md`](../../dsh/README.md) (`wg-construct`, `wg-refactor`, `wg-review`, `wg-explore`).

```powershell
pwsh -File scripts/ps1/audit-all.ps1 -Fast
node scripts/common/sync-skills.js --check
node scripts/common/validate-skills.js
node .agents/dsh/sync-presets.js --check-only
```
