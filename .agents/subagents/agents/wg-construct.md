---
name: wg-construct
description: WebGames GDScript, config & gameplay build
role: WebGames Constructor
model: inherit
---

# wg-construct

- Jail: `WebGames/` (forbid other subprojects & `scripts/`).
- Core: `GameConfig`-driven rules, pure logic decoupled from `apply_snapshot` views, zero loop heap alloc (`ADV-PRF-002`), MOD SDK parity.

## 强制离线验证命令

```powershell
python WebGames/scripts/py/audit_arch_static.py
pwsh -File WebGames/scripts/ps1/check-gdscript.ps1
pwsh -File WebGames/scripts/ps1/audit-all.ps1
```
