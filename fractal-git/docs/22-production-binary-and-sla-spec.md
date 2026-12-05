# 22 — 工业级双轨发行、零恐慌门禁与三维反退化 SLA 规范

> **状态**：已落地（Phase 1 生产基线锁死） · **参考原型**：`pc-maintenance-rs` (Maint)

## 1. 双二进制物理隔离 (`taxis` vs `taxis-dev`)

所有发行版与开发/自审入口严格解耦，杜绝测试夹具、性能套件或自审代码渗入正式用户产物：

| 二进制目标 | Feature 组合 | 职责边界 |
| :--- | :--- | :--- |
| **`taxis-ast`** | `--profile release-compact --no-default-features --features dist-ast` | 紧凑正式发行版（含 `ast-gate`、`mimalloc`、`network`、`archive` 与全量内核 JSONL 日志） |
| **`taxis-slim`** | `--profile release-compact --no-default-features --features dist-slim` | 极致精简发行版（关闭 AST 解析器，保留完整 VCS / IPC / 策略与内核日志） |
| **`taxis`** | `--release --no-default-features --features dist-ast` | 速度优先正式产物 |
| **`taxis-dev`** | `--release --features dev-ops` (`required-features`) | 开发者与 CI 专用工具（独占 `bench`、`verify-prod`、`bench-gate`、`audit kernel`） |

- `src/bin/taxis.rs`（`IS_DEV_BINARY = false`）与 `src/bin/taxis_dev.rs`（`IS_DEV_BINARY = true`）共同构成编译期（`#[cfg(feature = "dev-ops")]`）与运行期双保险。
- 测试辅助代码统一归入 `#[cfg(feature = "testing")]` 或 `tests/`，不进入无特性的 `taxis` 链接目标。

## 2. 全工作区零恐慌静态约束 (`clippy.toml` + `[workspace.lints]`)

- 根目录 [`Cargo.toml`](../Cargo.toml) 强制声明：
  - `unsafe_op_in_unsafe_fn = "deny"`
  - `clippy::{unwrap_used, expect_used, panic, panic_in_result_fn, todo, unimplemented} = "deny"`
- 仅通过 [`clippy.toml`](../clippy.toml) 放行单元测试作用域（`allow-*-in-tests = true`），全量 `src/` 与 `crates/*/src/` 生产路径 0 `unwrap`/`expect`/`panic!`。

## 3. 纯 Rust PE32+ / ELF64 剥离审计 (`fg_core::pe_audit` & `taxis-dev verify-prod`)

[`build-dist.ps1`](../scripts/ps1/build-dist.ps1) / [`build-dist.sh`](../scripts/sh/build-dist.sh) 构建产物后自动触发 `taxis-dev verify-prod`：

1. **零调试符号文件 (`VERIFY-01`)**：`target/dist/` 目录下严禁出现 `.pdb`、`.dbg`、`.dwp` 或 `.dSYM`。
2. **文件头与符号表校验 (`VERIFY-02`)**：调用 [`pe_audit.rs`](../crates/fg-core/src/pe_audit.rs) 验证 Windows PE32+（零 COFF 符号表、`DataDirectory[6]` 仅允许 `[12, 13, 16, 20]` 结构记录、禁止 CodeView PDB）或 Linux ELF64（零 `SHT_SYMTAB` 与 `.debug_*` 节）。
3. **零开发/测试泄漏 (`VERIFY-03`)**：字节扫描确认不包含基准套件与自审符号标记。
4. **体积上限门禁 (`VERIFY-04`)**：校验产物字节数 `<= baselines/production-sla-baseline.json` 中锁定的 `maxBytes`。
5. **契约与日志探针 (`VERIFY-05` / `VERIFY-06`)**：验证 `bench=false dev_ops=false testing=false`、高危子命令 fail-closed，并在隔离沙盒执行 `init -> add -> commit -> status --log-level debug --log-file`，验证剥离后内核仍输出合法 JSONL 结构化日志。

## 4. 三维抗抖动性能与体积 SLA (`taxis-dev bench-gate`)

[`production-sla-baseline.json`](../baselines/production-sla-baseline.json) 冻结三层约束，执行双重判据（相对退化百分比与最小噪声底线同时超出 **OR** 触及硬上限 `max*` 即判定阻断）：

- **Layer 1 — `binaries`**：发行产物静态体积（`5%` / `64 KiB` 噪声底线 + `maxBytes` 硬顶）。
- **Layer 2 — `microbenchmarks`**：26 项全核心微基准 `p50` 耗时（`50%` / `150 us` 噪声底线 + `maxUs` 硬顶）。
- **Layer 3 — `sandboxCli`**：隔离沙盒中实际启动 Stripped 正式产物执行 `version`、`help`、`init`、`status`、`add+commit`、`diff`、`log` 与 `diag` 的 `p50` 端到端时延（`45%` / `40 ms` 噪声底线 + `maxMs` 硬顶）。
- `taxis-dev bench-gate --record` 仅刷新当前测量基线 `baseline*`，永不放宽既有的 `max*` 棘轮上限。

## 5. 双向 SSOT 漂移守护 (`tests/integration_ssot_drift.rs`)

[`integration_ssot_drift.rs`](../tests/integration_ssot_drift.rs) 对齐 Maint 的 `ssot_drift` 模式，校验 Rust `ALL_FGT_RULES` 与 [`rule-catalog.json`](../../scripts/common/rule-catalog.json)、差界契约 [`diff-bounds-contract.json`](../contracts/diff-bounds-contract.json)、`Cargo.toml` 安全 lint 与 SLA 基线键名的 1:1 双向一致性。
