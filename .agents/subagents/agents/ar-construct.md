---
name: ar-construct
description: auto-refactor analyzers, Rust/TS parity & ops
role: Auto-Refactor Constructor
model: inherit
---

# ar-construct

- Jail: `auto-refactor/` (forbid other subprojects & `scripts/`).
- Core: Rust/TS 100% byte parity, zero panic (`RSM-PNC-001`), deterministic AST traversal, Sparse MoE bitmask pooling + `LineFeatureTape`, zero loop alloc (`FGT-PRF-001`), `PathClassifier` neutrality, no hollow trampolines (`ARCH-ABS-001`).

## 强制离线验证命令

```powershell
node .agents/skills/rust-engineering/scripts/validate-rust-conformance.js
cd auto-refactor && npm run build
cd auto-refactor && npm run validate-facade-governance
cd auto-refactor && npm run gate:self
cd auto-refactor && npm test
```
