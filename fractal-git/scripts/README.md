# Fractal Git 工程构建与门禁维护脚本集

> **所属模块**：`fractal-git/scripts/`  
> **核心使命**：提供跨平台（Windows pwsh / Linux bash / Node common）双轨构建、测试、单向拓扑与门禁验证自动化工具链。

---

## 脚本速查表

| 脚本路径 | 平台/Shell | 换行契约 | 核心职责 | 调用示例 |
| :--- | :--- | :---: | :--- | :--- |
| **`ps1/build.ps1`** | Windows (pwsh 7+) | **CRLF** | 执行内核子系统拓扑、Plumbing 等价性、TS 门面与 Rust 完整构建 | `pwsh -File scripts/ps1/build.ps1` |
| **`ps1/build-dist.ps1`** | Windows (pwsh 7+) | **CRLF** | 输出精简双发行版至 `target/dist/`（`taxis-ast.exe` 与 `taxis-slim.exe`） | `pwsh -File scripts/ps1/build-dist.ps1` |
| **`ps1/audit-taxis.ps1`** | Windows (pwsh 7+) | **CRLF** | Taxis 五级质量与性能门禁总督（拓扑、全量回归、基准棘轮、综合分、晋级账本） | `pwsh -File scripts/ps1/audit-taxis.ps1 -Fast` |
| **`ps1/gate-rust.ps1`** | Windows (pwsh 7+) | **CRLF** | Rust 规范质量门禁（rustfmt, clippy -D warnings, 零堆分配, 单测） | `pwsh -File scripts/ps1/gate-rust.ps1` |
| **`sh/build.sh`** | Linux / WSL (bash) | **LF** | 遵循 `set -euo pipefail` 的 Linux 完整构建与测试流水线 | `bash scripts/sh/build.sh` |
| **`sh/build-dist.sh`** | Linux / WSL (bash) | **LF** | 输出精简双发行版至 `target/dist/`（`taxis-ast` 与 `taxis-slim`） | `bash scripts/sh/build-dist.sh` |
| **`sh/audit-taxis.sh`** | Linux / WSL (bash) | **LF** | 遵循 `set -euo pipefail` 的 Linux 五级质量门禁运行器 | `bash scripts/sh/audit-taxis.sh` |
| **`sh/gate-rust.sh`** | Linux / WSL (bash) | **LF** | 遵循 `set -euo pipefail` 的 Linux Rust 规范门禁验证 | `bash scripts/sh/gate-rust.sh` |
| **`common/validate-crate-topology.js`** | 跨平台 (Node.js) | **LF** | 校验 10 大内核子系统单向无环依赖 DAG 与层级隔离 (`FGT-DEP-001`) | `node scripts/common/validate-crate-topology.js` |
| **`common/validate-git-parity.js`** | 跨平台 (Node.js) | **LF** | 校验 Git Plumbing 编解码与目录尾斜杠排序的 字节严格等价性 (`FGT-OBJ-001`) | `node scripts/common/validate-git-parity.js` |
| **`common/lib/git-parity-vectors.js`** | 跨平台 (Node.js) | **LF** | 承载 Git 对等校验的静态对象向量数据集与夹具构造器，供 `validate-git-parity.js` 消费 | 被 `validate-git-parity.js` 引用 |
| **`common/validate-gate-bridge.js`** | 跨平台 (Node.js) | **LF** | 校验提交预审区门禁桥的规则 SSOT 闭包与延迟预算 (`FGT-BRG-001`) | `node scripts/common/validate-gate-bridge.js` |
| **`common/check-zero-alloc-boundary.js`** | 跨平台 (Node.js) | **LF** | 静态扫描 Rust 生产代码循环内的瞬态堆分配与裸 unwrap (`FGT-PRF-001`) | `node scripts/common/check-zero-alloc-boundary.js` |
| **`common/resolve-cargo.js`** | 跨平台 (Node.js) | **LF** | 工具链单一真源解析：按 显式覆盖 → rustup shim → rustup toolchain 根（稳定版优先）→ PATH 的顺序定位 cargo，解析到裸 toolchain 二进制时同步钉住 `RUSTC`；与 `scripts/ps1/lib/gate-runtime.ps1` 的 `Resolve-GateCargoCommand` 逐条对应，避免两个运行时对「有没有工具链」给出不同答案 | `node scripts/common/resolve-cargo.js`、`validate-perf-baseline`、`run-audit-report` |
| **`common/validate-perf-baseline.js`** | 跨平台 (Node.js) | **LF** | 微基准耗时棘轮：以 15% 容差包络对照 `baselines/taxis-perf.baseline.json`，经 `resolve-cargo` 调用而非假定 PATH 可用 (`TB-REGRESSION`) | `node scripts/common/validate-perf-baseline.js` |
| **`common/run-audit-report.js`** | 跨平台 (Node.js) | **LF** | 质量报告聚合：静态检查 + `cargo test --workspace` 全量回归（或经 `--cargo-test-summary <jsonPath>` 严格 schema 校验复用 `audit-taxis.{ps1,sh}` 预计算测试摘要，缺失/非法即 fail-closed 回退完整 `cargo test`）+ auto-refactor AST 深扫，产出 `reports/audit-latest.json`；未产出解析结果的测试运行计入失败位，使「检查数」与「终态判定」不相矛盾 | `node scripts/common/run-audit-report.js` |
| **`common/run-hosted-repo-parity.js`** | 跨平台 (Node.js) | **LF** | 托管小项目仓库 Git 与 Taxis 双引擎端到端对拍：验证 `describe --tags`、`log --follow`、`push --dry-run`、真实落盘 `push` + `git fsck --full`，并校验 `git-export` 闭环拒绝与原生 `doctor` 体检 | `node scripts/common/run-hosted-repo-parity.js` |

> **关于根级 `scripts/build.{ps1,sh}`**：该目录下不提供门面调度跳板。此前的跳板有效代码不足 3 行，仅做参数透传，同时违反 `EXT-DIR-001`（`.ps1` 应归 `ps1/`、`.sh` 应归 `sh/`）与 `ARCH-ABS-001`（单行透传跳板消融），也不满足 `ARCH-FAC-001` 的 $\text{ELOC} \ge 15$ 实质承载门限。请直接调用语言域内的脚本：
> - Windows: `pwsh -File scripts/ps1/build.ps1`
> - Linux/WSL: `bash scripts/sh/build.sh`


---

## 跨平台执行契约与子进程规则
1. **工作目录显式隔离**：脚本内部一律使用相对于项目根目录的规范化完整路径或 `$PSScriptRoot` / `$(dirname "$0")` 定位，防止跨目录漂移；
2. **非交互模式守卫**：脚本默认以非交互静默模式运行，适合 CI 流水线或 Agent 自动化调用；
3. **零黑话纪律**：输出信息一律为纯客观技术事实，严禁堆砌执行数字流水账或情感形容词。
