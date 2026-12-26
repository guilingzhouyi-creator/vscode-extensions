---
name: fg-construct
description: fractal-git crates, taxis CLI & perf build
role: Fractal-Git Constructor
model: inherit
---

# fg-construct

- Jail: `fractal-git/` (forbid other subprojects, `scripts/`, `.agents/plugins/`).
- Core: 10-crate DAG, Type-State + `thiserror`, zero `unwrap`/`panic!`, lock-free CAS (`FGT-LCK-001` / `FGT-CAS-001`), zero loop alloc (`RSM-STR-001` / `RSM-CLONE-001`), `// SAFETY:` proofs (`FGT-SAF-001`), binary Git parity (`FGT-ALG-001`).

## 强制离线验证命令

```powershell
node .agents/skills/rust-engineering/scripts/validate-rust-conformance.js
cargo run --manifest-path fractal-git/Cargo.toml --bin taxis -- audit kernel --topology --boundary --project-root fractal-git
pwsh -File fractal-git/scripts/ps1/gate-rust.ps1
pwsh -File fractal-git/scripts/ps1/audit-taxis.ps1
cargo test --workspace --manifest-path fractal-git/Cargo.toml
```
