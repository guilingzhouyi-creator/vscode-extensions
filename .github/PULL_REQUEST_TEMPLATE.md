## Summary

<!-- Replace this comment with concise factual bullets explaining what changed, why, and affected subprojects. -->
<!-- Optional details: Trigger & Before/After, Sibling Check, Red->Green test evidence, Unrun checks. -->
<!-- Attribution trailer for ported patches/fixtures: Co-authored-by: <login> <id+login@users.noreply.github.com> -->
<!-- Example breaking trailer (only when title uses `!`): BREAKING CHANGE: <migration steps> -->

## Scope

- [ ] `auto-refactor` — Static analysis engine & native crates (`area: auto-refactor`)
- [ ] `workspace-timing` — VS Code extension (`area: workspace-timing`)
- [ ] `WebGames` — Godot game workspace (`area: webgames`)
- [ ] `fractal-git` — Rust Git kernel & Taxis daemon (`area: fractal-git`)
- [ ] Governance, Gates, Docs, or CI (`area: governance`, `area: ci`, `area: docs`)

## Safety & Contracts

- [ ] Preserves `MITNC-1.0` root `LICENSE`, `package.json`, and `Cargo.toml` `license-file` declarations
- [ ] No new hook bypass (`--no-verify`), lowered baselines, or skipped assertions
- [ ] Fixture tests invoking `git` strip parent `GIT_*` hook variables (`GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_QUARANTINE_PATH`, etc.)
- [ ] Files satisfy UTF-8 no BOM, single EOF newline (`.ps1` CRLF, others LF), and no absolute paths or `file` scheme URIs
- [ ] PR title follows `<type>(<scope>)[!]: <subject>` and branch matches `FGT-TOP-001` taxonomy

## Verification Gate

- [ ] `node scripts/common/pr-pipeline.js lint-pr` (or `pr-review.yml` green)
- [ ] Domain tests executed (`auto-refactor` / `workspace-timing` / `WebGames` / `fractal-git`)
- [ ] `node scripts/common/gate-receipts.js selftest` (when touching `.githooks/` or gate scripts)
- [ ] Relevant GitHub Actions CI checks passed without `cancelled` status
