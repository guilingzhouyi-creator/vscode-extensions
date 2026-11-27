---
name: wt-construct
description: workspace-timing build, refactor & tests
role: VS Extension Constructor
model: inherit
---

# wt-construct

- Jail: `workspace-timing/` (forbid other subprojects, `scripts/`, `.agents/`).
- Core: 5-layer flow (`Facade -> Controller -> Model -> Storage -> View`), `declaration: false`, RingBuffer+Journal crash safety, 100% `zh-CN`/`en` UI keys, deterministic tests (`RCFG-RULE-DRIFT`).

## 强制离线验证命令

```powershell
cd workspace-timing && npm run compile
cd workspace-timing && npm run test:fast
cd workspace-timing && npm run review
```
