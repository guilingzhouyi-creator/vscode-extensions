# Fractal Git 核心技术文档库索引

> **模块定位**：工作区第四大核心系统 (`fractal-git/`) 技术文档总索引
> **关联蓝图真源**：[`docs/agent-native-system-blueprint.md`](../../docs/agent-native-system-blueprint.md) §六
> **历史档案归档说明**：Taxis 早期阶段性施工进度记录已封存至工作区归档目录 [`archive/fractal-git/07-taxis-construction-progress.md`](../../archive/fractal-git/07-taxis-construction-progress.md)（只读存证，不参与活跃维护）。

---

## 专册目录导航

| 案卷编号 | 案卷标题 | 核心议题与真实范围界定 |
| :--- | :--- | :--- |
| [**`01-architecture-principles.md`**](01-architecture-principles.md) | **架构第一性原理与五层分形拓扑规范** | 阐明五层 D/F 安全分形命名空间（`main` / `integration` / `cell/<c>/main` / `cell/<c>/card/<k>/main` / `.../sub/<a>`）、父级私有工作树与部门集成主树的隔离律、双载荷提交结构与两道人类治理关卡。 |
| [**`02-ecosystem-survey-and-lessons.md`**](02-ecosystem-survey-and-lessons.md) | **现代 Git 生态与相关项目设计借鉴** | 客观评估 `gitoxide`（分层设计借鉴，无 `gix-*` 依赖）、`jj`、`plasma-ai/fractal` 与 `hatchzip` 的架构取舍，说明 Taxis 独立纯 Rust 10-crate 实现与原生 `.taxis/` 数据协议边界。 |
| [**`03-pre-review-zone-and-auto-gating.md`**](03-pre-review-zone-and-auto-gating.md) | **提交预审门禁、静态检查器与检疫隔离规约** | 阐明 `fg-gate` 内置静态启发式检查（TKCV）、静态变异候选与外部执行适配器契约（IKCE）、Jeffreys Beta 信用评估、`.taxis/quarantine/` 隔离与 `refs/fractal/telemetry/*` 审计链的实际边界。 |
| [**`04-lockless-in-memory-engine.md`**](04-lockless-in-memory-engine.md) | **内存虚拟树索引、TAXC 容器锁与对象物化内核** | 区分内存态无共享 `InMemoryIndexTree` 组装、`.taxis/objects/` 不可变 CAS 写入，以及多进程下 `.taxis/repo.txc` 经 `ContainerFileLock` 串行原子提交的真实并发模型。 |
| [**`05-advanced-algorithms-and-poset-mathematics.md`**](05-advanced-algorithms-and-poset-mathematics.md) | **算法算子与数据结构实现说明** | 阐述 CCD v2 单调校正提交日期、不相交路径合并优化、256-bit 路径 Bloom 过滤、SWAR/Myers/Histogram 差分、Elias-Fano 压缩、SpacePlan 离散水位仿真及线性里程碑归约。 |
| [**`06-anthropic-scion-benchmark-and-parity-spec.md`**](06-anthropic-scion-benchmark-and-parity-spec.md) | **Anthropic Scion 架构对比与基准压测目标规范** | 对比云端集中式 Scion 与本地优先 Taxis 的定位差异；明确区分已落地的微基准/单线程 E2E 套件与尚未实现的远期大规模压测目标。 |
| [**`08-taxis-in-place-storage-engine.md`**](08-taxis-in-place-storage-engine.md) | **Taxis 原位存储引擎 (TIPSE) 规约** | 阐明逆向尾部截断（Tail-First）、前向打洞（Hole Punching）、SpacePlan 离散水位预审、WAL 恢复、Bundle 消费与低磁盘分片重打包（Pack Slicing）。 |
| [**`09-test-cache-and-telemetry-audit-spec.md`**](09-test-cache-and-telemetry-audit-spec.md) | **隔离工作区、内核静态检查与遥测审计规约** | 说明工作树隔离与路径防逃逸、TKCV 静态规则集、IKCE 静态诊断 vs 实测变异分界、贝叶斯信用、HMAC-SHA1 紧凑遥测链（与 v1 SM3 权威回执的区分）及分层归约。 |
| [**`10-single-threaded-e2e-benchmark-and-progressive-projection.md`**](10-single-threaded-e2e-benchmark-and-progressive-projection.md) | **单串行端到端基准评测规约** | 规范 `src/bench/e2e/` 单核评测流水线，明确 6 文件/23 对象小规模夹具与「进程内虚拟挂载 vs `git clone` 子进程物理检出」的测量口径边界。 |
| [**`11-taxc-native-container-and-repo-layout.md`**](11-taxc-native-container-and-repo-layout.md) | **TAXC v2 原生二进制容器与 `.taxis/` 布局规约** | 详解 24B Header / 28B 节表 / 8B Trailer 字节布局、6 步校验顺序、10 类闭环节（8 必选 + `IDMP`/`WKFL` 2 可选）、`SectionTxn` 单锁事务、`fs_atomic`/`WalJournal` 恢复、`RepoConfig::load_global_only` 层边界与 `Dev`/`Release` 模式。 |
| [**`12-cli-command-surface-daemon-ipc-and-protocols.md`**](12-cli-command-surface-daemon-ipc-and-protocols.md) | **CLI 命令面、常驻守护进程 IPC 与协议边界规约** | 列出 100 个活跃子命令（92 常驻 + 8 特性开关命令）与 14 个已退役命令、`--log-level`、`OdbRouter`/`PackWindowReader`/`GitTreeRef`/`CommitMaterializer`/`RepoView` 热路径、守护进程 `Condvar` 停机与 `exec_commit`、TS 桥接及 `--e2e --native`。 |
| [**`13-policy-vault-authority-and-promotion-security-model.md`**](13-policy-vault-authority-and-promotion-security-model.md) | **策略保险箱、内置钩子管道与晋级鉴权安全模型** | 详解 `.taxis-policy.{txp,seal}` 四态闭环校验、`QuarantineFileLock`、`fg-gate` 硬化包络与 `lexicon_terms.rs` 拆分、`gate-bridge.ts` / `validate-rust-conformance.js` 一致性、`HMAC-SM3` 鉴权与 `PROMOTION-BRIDGE-05`。 |
| [**`ALGORITHMIC_OPTIMIZATION_SURVEY.md`**](ALGORITHMIC_OPTIMIZATION_SURVEY.md) | **算法优化调研与远期演进路线（研究提案）** | 针对现有基线的算法调研报告，涵盖 `select9`、PTHash、LeapCDC/WideCDC、GRAIL、HAMT、LOUDS 与 COLA 等**待演进研究方向**（非当前已实现特性）。 |
| [**`quality-evidence.md`**](quality-evidence.md) | **质量证据 v1 数据契约** | 说明 Rust／TypeScript 共用 schema、RFC 8785 规范字节、SM3/HMAC-SM3 回执签名范围及旧记录兼容边界。 |
| [**`ARCHITECTURE.md`**](ARCHITECTURE.md) | **系统架构总览与接口速查手册** | 涵盖五层分形拓扑、原生 TAXC v2 存储布局、内核验证边界、10-crate 依赖矩阵、CLI 命令与基准口径说明。 |
| [**`DIRECTORY_SPEC.md`**](DIRECTORY_SPEC.md) | **全域目录职责矩阵与单向依赖扩展指引** | 规范 10 大内核子系统物理职责、单向依赖 DAG 拓扑图与架构扩展路由准则。 |

---

## 客观实测基线总览 (Verified Metrics & Scope)

> 以下数值均来自对应环境的实际测量，必须结合测试规模与运行口径解读，不代表任意规模下的理论上限。

### 1. 代码规模、产物与测试覆盖
- **内核代码规模**：10 个 Rust 子系统 crate + CLI，当前实测 `474` 个生产 `.rs` 文件 / `138,113` LOC；`100` 个原生 CLI 子命令（`92` 常驻 + `5` `network` + `2` `archive` + `1` `bench`）；`crate-type = ["rlib"]`（无 `gix-*` 依赖、无 C/N-API 动态库）。
- **原生容器布局**：TAXC v2（`.taxis/repo.txc`），包含 `8` 个必选节（`META`/`HEAD`/`REFS`/`INDX`/`CONF`/`OPLG`/`PROM`/`WKTR`）与 `2` 个按需可选节（`IDMP`/`WKFL`）；原生仓库内无 `.git`、`HEAD`、`refs/`、`index`、`config`、`hooks/`、`MERGE_HEAD`、`CHERRY_PICK_HEAD`、`REVERT_HEAD`、`rebase-merge` 文件/目录。
- **Linux x86_64 发行产物体积**（Rust 1.99.0 + `mold`）：
  - `release`（默认全特性）：`8.2 MiB`（`8,528,264` 字节）
  - `release`（`--no-default-features` 纯本地）：`6.1 MiB`（`6,386,808` 字节）
  - `release-compact`（`--no-default-features` 纯本地紧凑）：`4.3 MiB`（`4,462,856` 字节）
- **回归测试与对等校验**：`1,439` 项 Rust 单元/集成测试 + `79` 项 TypeScript 测试 = `1,518` 项通过；`57/57` 项 Git 二进制对象对等向量与系统 `git` 逐字节一致（Windows Git 2.51.2 / Linux Git 2.47.3）。

### 2. 微基准实测（`taxis bench -m 5`, `release` 配置）
| 指标 | Linux 实测 | Windows 实测 | 说明 |
| :--- | :---: | :---: | :--- |
| `corrected_commit_date_cutoff_o1` | `1 ns` | `< 1 ns` | CCD v2 标量负向快速否定比较 |
| `bloom_filter_path_query` | `16 ns` | `16 ns` | 256-bit 路径 Bloom 单次查询 |
| `buffer_pool_thread_local_freelist` | `6 ns` | `16 ns` | 线程局部 `PageBufferPool` 复用 |
| `byte_lru_cache_budget_eviction` | `48 ns` | `55 ns` | 字节预算 LRU 写入/淘汰 |
| `elias_fano_random_access_32k` | `8 ns` | `8 ns` | 32K 序列随机访问 |
| `pack_window_reader_64k_lru` | `72 ns` | `166 ns` | 64KB 窗口分片读取 |
| `odb_router_packed_cold_read` | `485 ns` | `684 ns` | Pack 路由冷读 |
| `canonical_tree_diff_streaming` | `739 ns` | `814 ns` | 规范树流式差分 |
| `myers_diff_swar_tokens` | `1.28 µs` | `1.73 µs` | 词元化差分 |
| `dag_walker_merge_base_deep_history` | `3.44 µs` | `3.03 µs` | 深历史最近公共祖先 |
| `commit_message_guard_full` | `19.80 µs` | `20.04 µs` | 提交信息结构与禁词守卫 |

### 3. 5,000 文件纯原生 `.taxis/` CLI 实测（Linux `/tmp`, `release` 默认全特性）
在 `taxis init --dev` 新建仓库写入 5,000 个 `.rs` 文件（50 目录 × 100 文件）后的真实 CLI 进程端到端耗时（读命令取 5 次中位数）：
- `taxis add .`（5,000 文件首次冷暂存）：`157.31 ms`
- `taxis commit`（5,000 文件首次提交）：`107.53 ms`
- `taxis ls-files`（从 `repo.txc` `INDX` 读取 5,000 条记录）：`7.62 ms`
- `taxis status`（干净工作树全扫描）：`28.12 ms`；`taxis status -uno`（1 脏文件）：`25.65 ms`
- `taxis diff --stat`（1 脏文件 / 5,000 文件）：`25.02 ms`
- `taxis commit`（单文件增量提交）：`36.45 ms`
- `taxis worktree add wt-slice --mode virtual --scope pkg_00/`：`5.23 ms`
- `.taxis/` 落盘条目：仅含 `.taxis-policy.{seal,txp}`、`diagnostics`、`journal`、`objects`、`provenance.json`、`repo.txc`、`repo.txc.lock`（零 `.git` 布局文件）。

### 4. 单串行 E2E 夹具对比口径说明（`src/bench/e2e/`）
- 该套件使用 `6` 文件 / `23` 对象（`58 KB`）的确定性小规模夹具，对比 **系统 `git clone` 外部子进程全量检出** 与 **Taxis 进程内库调用原位解析 + 内存稀疏树挂载（不落盘工作树文件）**；因此其 `20 ms vs 272 ms`、`0 KB 物理工作树写入` 等指标反映的是「进程内虚拟挂载 vs 子进程物理检出」的机制差异，不可直接外推为同口径完整检出的倍速。详见 [`10-single-threaded-e2e-benchmark-and-progressive-projection.md`](10-single-threaded-e2e-benchmark-and-progressive-projection.md)。
