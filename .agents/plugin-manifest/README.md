# Workspace Governance & Engineering Suite (`workspace-governance`)

Lean runtime plugin bundle consolidating the DSH governance mode family. Root `AGENTS.md`, <!-- METRICS:BEGIN skill-count -->**24 项**<!-- METRICS:END skill-count --> `.agents/skills/`, and <!-- METRICS:BEGIN subagent-preset-count -->**10 条**<!-- METRICS:END subagent-preset-count --> `.agents/subagents/agents/*.md` templates stay outside this runtime folder to prevent duplicate context injection and custom-agent quota multipliers; full distributable bundles (including `agents/*.md`, `rules/AGENTS.md`, and `skills/*/SKILL.md`) mirror to `.agents/plugin-packages/workspace-governance/`.

---

## 1. Bundle Layout

```
.agents/plugins/workspace-governance/   # Lean runtime plugin (no duplicate rules/skills/agents or idle MCPs)
├── plugin.json                         # Bundle metadata & activation manifest
├── README.md                           # Bundle architecture & lifecycle guide
├── mcp_config.json                     # Empty by default (add MCPs on demand)
└── assets/logo.svg                     # Vector badge (128x128)
```

Full export parity (including `agents/*.md`, `rules/AGENTS.md`, and `skills/*/SKILL.md`) mirrors to `.agents/plugin-packages/workspace-governance/` via `sync-skills.js` and is verified by `validate-skills.js` and `validate-subagent-catalog.js`.

---

## 2. DSH & Verification

Sinks `AGENTS.md` Path Jail constraints into [`../../dsh/bundle/`](../../dsh/bundle/) & [`.agents/dsh/README.md`](../../dsh/README.md) (`wg-construct`, `wg-refactor`, `wg-review`, `wg-explore`).

```powershell
pwsh -File scripts/ps1/audit-all.ps1 -Fast
node scripts/common/sync-skills.js --check
node scripts/common/validate-skills.js
node .agents/dsh/sync-presets.js --check-only
```
