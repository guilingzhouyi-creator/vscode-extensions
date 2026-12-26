# Fractal Git 核心技术文档库索引

> **模块定位**：工作区第四大核心系统 (`fractal-git/`) 技术文档总索引
> **关联蓝图真源**：[`docs/agent-native-system-blueprint.md`](../../docs/agent-native-system-blueprint.md) §六
> **历史档案归档说明**：Taxis 早期阶段性施工进度记录已封存至工作区归档目录 [`archive/fractal-git/07-taxis-construction-progress.md`](../../archive/fractal-git/07-taxis-construction-progress.md)（只读存证，不参与活跃维护）。

---

## 专册目录导航

| 案卷编号 | 案卷标题 | 核心议题与真实范围界定 |
| :--- | :--- | :--- |
| [**`01-architecture-principles.md`**](01-architecture-principles.md) | **架构第一性原理与五层分形拓扑规范** | 阐明五层 D/F 安全分形命名空间（`main` / `integration` / `cell/<c>/main` / `cell/<c>/card/<k>/main` / `.../sub/<a>`）、父级与链接工作树私有投影隔离、Ring 0 ↔ Ring 1 双层治理分工、双载荷提交结构与两道人类治理关卡。 |
| [**`02-ecosystem-survey-and-lessons.md`**](02-ecosystem-survey-and-lessons.md) | **现代 Git 生态与相关项目设计借鉴** | 客观评估 `gitoxide`（分层设计借鉴，无 `gix-*` 依赖）、`jj`、`plasma-ai/fractal`、`hatchzip` 与 `layerfs` 的架构取舍，说明 Taxis 独立纯 Rust 10-crate 实现与原生 `.taxis/` 数据协议边界。 |
| [**`03-pre-review-zone-and-auto-gating.md`**](03-pre-review-zone-and-auto-gating.md) | **提交预审门禁、静态检查器与检疫隔离规约** | 阐明 `fg-gate` TKCV 词法/结构检查、`audit_engine`（Oxc JS/TS、`syn` Rust、Aho-Corasick+香农熵密钥扫描、有界 Shell 污点）、零 TOCTOU 索引快照审查、IKCE 实测契约、Jeffreys Beta 信用、`.taxis/quarantine/` 及 Ring 1 `taxis audit ingest` 回流边界。 |
| [**`04-lockless-in-memory-engine.md`**](04-lockless-in-memory-engine.md) | **内存虚拟树索引、TAXC 容器锁与对象物化内核** | 区分内存态 `InMemoryIndexTree` 组装、`.taxis/objects/` 不可变 CAS 写入、链接工作树私有 `index.txi`/`workflow.txw` 隔离、单遍并行状态扫描与 `.taxis/repo.txc` 经 `ContainerFileLock` 原子提交的真实并发模型。 |
| [**`05-advanced-algorithms-and-poset-mathematics.md`**](05-advanced-algorithms-and-poset-mathematics.md) | **算法算子与数据结构实现说明** | 阐述 CCD v2 单调校正提交日期、不相交路径合并优化、256-bit 路径 Bloom 过滤、SWAR/Myers/Histogram 差分、Elias-Fano 压缩、SpacePlan 离散水位仿真及线性里程碑归约。 |
| [**`06-anthropic-scion-benchmark-and-parity-spec.md`**](06-anthropic-scion-benchmark-and-parity-spec.md) | **Anthropic Scion 架构对比与基准压测目标规范** | 对比云端集中式 Scion 与本地优先 Taxis 的定位差异（含链接工作树私有 `HEAD`/`index.txi`/`workflow.txw` 与完整生命周期对等）；区分已落地基准与远期压测目标。 |
| [**`08-taxis-in-place-storage-engine.md`**](08-taxis-in-place-storage-engine.md) | **Taxis 原位存储引擎 (TIPSE) 规约** | 阐明逆向尾部截断（Tail-First）、前向打洞（Hole Punching）、SpacePlan 离散水位预审、WAL 恢复、Bundle 消费与低磁盘分片重打包（Pack Slicing）。 |
| [**`09-test-cache-and-telemetry-audit-spec.md`**](09-test-cache-and-telemetry-audit-spec.md) | **隔离工作区、内核静态检查与遥测审计规约** | 说明工作树全生命周期与 `WKTR` v2 锁定、TKCV 词法引擎拆分、`audit_engine` 密钥/污点/AST 硬化、`verify --exec` 进程树隔离（`verify_exec_job`）、IKCE 实测分界与 `audit ingest` 摘要链。 |
| [**`10-single-threaded-e2e-benchmark-and-progressive-projection.md`**](10-single-threaded-e2e-benchmark-and-progressive-projection.md) | **单串行端到端基准评测规约** | 规范 `src/bench/e2e/` 单核评测流水线，明确 6 文件/23 对象小规模夹具与「进程内虚拟挂载 vs `git clone` 子进程物理检出」的测量口径边界。 |
| [**`11-taxc-native-container-and-repo-layout.md`**](11-taxc-native-container-and-repo-layout.md) | **TAXC v2 原生二进制容器与 `.taxis/` 布局规约** | 详解 24B Header / 28B 节表 / 8B Trailer 字节布局、10 类闭环节（8 必选 + `IDMP`/`WKFL`）、`projections/<wt_id>/` 链接工作树私有存储、`WKTR` v2 锁扩展、`SectionTxn` 单锁事务及 `fs_atomic`/`WalJournal` 恢复。 |
| [**`12-cli-command-surface-daemon-ipc-and-protocols.md`**](12-cli-command-surface-daemon-ipc-and-protocols.md) | **CLI 命令面、常驻守护进程 IPC 与协议边界规约** | 列出 104 个活跃子命令（96 常驻 + 8 特性开关命令，含 `view`、`vfs`、`checkpoint`、`seed`、`schema --calls`、`audit ingest` 与 `worktree` 全生命周期）与 14 个已退役命令、4 级状态引擎与统一分片 SIEVE 热路径、14 类 IPC 消息（含 `QueryFsMonitorDirty`/`FsMonitorDirtyReply`）、Ring 1 TS 适配器及 `--cache` / `--e2e --native`。 |
| [**`13-policy-vault-authority-and-promotion-security-model.md`**](13-policy-vault-authority-and-promotion-security-model.md) | **策略保险箱、内置钩子管道与晋级鉴权安全模型** | 详解 `.taxis-policy.{txp,seal}` 四态闭环、`QuarantineFileLock`、零 TOCTOU `HookContext::staged_blobs` 钩子审计、`merge` 干净合入增量扫描、`PolicyFloor` 预设与 `HMAC-SM3` 鉴权及 `audit ingest` 外部证据封印。 |
| [**`14-materialized-ring-cache-and-ephemeral-overlay.md`**](14-materialized-ring-cache-and-ephemeral-overlay.md) | **三级物化环形缓存、零落盘叠加层与临时检查点架构规范** | 阐明 L1/L2/L3 三级 SIEVE 环形缓存与温槽位增量重切片、`EphemeralOverlay` (`taxis vfs`)、受 Ring 0 晋级护栏约束的 MCTS 临时检查点 (`taxis checkpoint`)、正交 `EnvSeedLayer` (`taxis seed`)、策略门控 `.taxis-lww` 与 `taxis schema --calls` 调用契约自省。 |
| [**`15-generalized-taxonomy-hooks-and-loose-object-model.md`**](15-generalized-taxonomy-hooks-and-loose-object-model.md) | **泛化双轨文件分类、三层细粒度自定义钩子、结构化日志 GC 与松散对象数学定位** | 阐明 `HygieneProfile` 四档卫生配置、双轨 `FileTaxonomyPolicy`、三层 16 阶段 `HookPipeline`（`hook_dispatch*`）与受限自定义钩子、JJ 风格结构化日志分层 GC（`log_gc`）及松散对象数学定位。 |
| [**`16-large-tree-worktree-engine-and-fsmonitor.md`**](16-large-tree-worktree-engine-and-fsmonitor.md) | **大目录与大文件工作树状态内核、`TXWC` v2 热侧车与守护进程 OS FSMonitor 规约** | 阐明 64 位 `IndexEntry`/`EntryStat`、4 桶 `ignore_compiled`、零依赖 Win32 `fs_enum_win`、64 KiB 3 模式流式 SHA-1（`streaming_hash`）、`worktree.txw`（`TXWC` v2：`CacheTreeNode` + `UntrackedCache`）及守护进程 OS FSMonitor 增量脏路径协议（`QueryFsMonitorDirty`/`FsMonitorDirtyReply`）。 |
| [**`17-dag-revset-sieve-cache-and-distribution-guide.md`**](17-dag-revset-sieve-cache-and-distribution-guide.md) | **统一 CommitGraph/DAG 祖先判定、CSR+RoaringBitmap Revset、16 分片 SIEVE 缓存与双轨发行打包指南** | 阐明统一 `CcdIndex` 单调校正日期与 DAG 祖先判定、扁平 CSR（`revset_csr`）+ `RoaringBitmap` 组合式 Revset 查询、16 分片抗扫描 `ShardedSieveCache`（`OdbRouter`/`LooseOdb`/`PackFile`/`DaemonHotCaches`）及双轨发行产物（`taxis-ast.exe` / `taxis-slim.exe`）打包规约。 |
| [**`18-developer-and-agent-operations-handbook.md`**](18-developer-and-agent-operations-handbook.md) | **开发者与 AI Agent 实战运维与故障排查手册** | 提供开发者与 AI Agent 在 `RepoMode::Normal`/`Strict` 初始化、严格 `TXPF v4` 策略保险箱、链接工作树、VFS 叠加层、守护进程 OS FSMonitor 与日志 GC 场景下的实战运维流程与故障排查指南。 |
| [**`19-simd-kernels-advanced-diff-and-dod-architecture.md`**](19-simd-kernels-advanced-diff-and-dod-architecture.md) | **SIMD 硬件原语、自适应高级差分与 DOD 零拷贝架构规约** | 阐明纯 Rust `std::arch` 运行时调度 `fg-core::simd`（CRC32C/文本扫描/公共前缀/10 前缀 `TeddyPrefilter`）、`AdvancedDiffEngine`（64/256 位位并行 Myers + Histogram + 移动块 + 可选 `wasm` 导出）、`morsel_pool`、零反序列化 `FlatIndxView`、移动守恒 5D ELOC 与移动感知三路合并。 |
| [**`22-production-binary-and-sla-spec.md`**](22-production-binary-and-sla-spec.md) | **工业级双轨发行、零恐慌门禁与三维反退化 SLA 规范** | 阐明 `taxis` vs `taxis-dev` 双二进制物理隔离、`clippy` 全仓零恐慌约束、纯 Rust PE32+/ELF64 剥离验证（`verify-prod`）、三层抗抖动 SLA 门禁（`bench-gate`）与双向 `ssot_drift` 校验。 |
| [**`ALGORITHMIC_OPTIMIZATION_SURVEY.md`**](ALGORITHMIC_OPTIMIZATION_SURVEY.md) | **算法优化调研与远期演进路线（研究提案）** | 针对现有基线的算法调研报告，涵盖 `select9`、PTHash、LeapCDC/WideCDC、GRAIL、HAMT、LOUDS 与 COLA 等**待演进研究方向**（非当前已实现特性）。 |
| [**`quality-evidence.md`**](quality-evidence.md) | **质量证据 v1 数据契约与 Ring 1 摄入协议** | 说明 Rust／TypeScript 共用 schema、RFC 8785 规范字节、SM3/HMAC-SM3 回执签名范围、旧记录兼容边界与 `taxis audit ingest` 外部证据摄入流程。 |
| [**`ARCHITECTURE.md`**](ARCHITECTURE.md) | **系统架构总览与接口速查手册** | 涵盖五层分形拓扑、原生 TAXC v2 与链接工作树布局、Ring 0 ↔ Ring 1 双层治理架构、10-crate 依赖矩阵、原生 CLI 命令面与基准口径说明。 |
| [**`DIRECTORY_SPEC.md`**](DIRECTORY_SPEC.md) | **全域目录职责矩阵与单向依赖扩展指引** | 规范 10 大内核子系统与新增模块物理职责、单向依赖 DAG 拓扑图及架构扩展路由准则。 |

---

## 客观实测基线总览 (Verified Metrics & Scope)

> 以下数值均来自对应环境的实际测量，必须结合测试规模与运行口径解读，不代表任意规模下的理论上限。

### 1. 代码规模、产物与测试覆盖
- **内核代码规模**：10 个 Rust 子系统 crate + CLI，`taxis audit kernel --topology --boundary` 审计 `10` 个 crate 与 `748` 个 Rust 文件全部通过（0 违规）；`crate-type = ["rlib"]`（无 `gix-*` 依赖、无 C/N-API 动态库）。
- **原生容器布局**：TAXC v2（`.taxis/repo.txc`），包含 `8` 个必选节（`META`/`HEAD`/`REFS`/`INDX`/`CONF`/`OPLG`/`PROM`/`WKTR`）与 `2` 个按需可选节（`IDMP`/`WKFL`），策略保险箱采用严格 `TXPF v4`（外层信封 `TXPF v1` / 内层负载 `POLICY_PAYLOAD_SCHEMA_VERSION = 4`，`v2`/`v3` 已退役并 fail-closed；`RepoMode::Normal` 下为可选启用的 opt-in vault）；链接工作树于 `<common_dir>/projections/<wt_id>/` 隔离维护各自私有的 `HEAD`、`index.txi`、`workflow.txw` 与 `cache/worktree.txw`（`TXWC` v2 热侧车）；原生仓库 `.taxis/` 顶层无 `.git`、`HEAD`、`refs/`、`index`、`config`、`hooks/`、`MERGE_HEAD`、`CHERRY_PICK_HEAD`、`REVERT_HEAD`、`rebase-merge` 文件/目录。
- **Windows `release-compact` 双轨发行产物**（`scripts/ps1/build-dist.ps1 -Variant all`，当前实测）：
  - `taxis-ast.exe`：`6.92 MiB`（`7,251,968` 字节）
  - `taxis-slim.exe`：`6.06 MiB`（`6,349,824` 字节）
- **Linux x86_64 发行产物体积**（Rust 1.99.0 + `mold`，历史 Linux 参考）：
  - `release`（默认全特性）：`8.2 MiB`（`8,528,264` 字节）
  - `release`（`--no-default-features` 纯本地）：`6.1 MiB`（`6,386,808` 字节）
  - `release-compact`（`--no-default-features` 纯本地紧凑）：`4.3 MiB`（`4,462,856` 字节）
- **历史基线回归与对等校验**：`1,572` 项 Rust 单元/集成测试 + `83` 项 TypeScript 测试 = `1,655` 项通过（历史基线记录）；`57/57` 项 Git 二进制对象对等向量与系统 `git` 逐字节一致（Windows Git 2.51.2 / Linux Git 2.47.3）。

### 2. Windows NTFS 大目录与大文件工作树实测（`taxis-ast.exe` vs `git.exe`）
在 Windows NTFS 工作树上对 `taxis-ast.exe`（`release-compact`）与系统 `git.exe` 进行同口径端到端耗时对比：

| 工作负载与场景 | `taxis-ast.exe` 实测 | `git.exe` 实测 | 对比与说明 |
| :--- | :---: | :---: | :--- |
| **自举仓 `fractal-git`**（676+ tracked，2,979 loose objs） | `96.57 ms`（warm） | `91.08 ms` | 启用 `worktree.txw`（18 KB `TXWC` v2 热侧车），由 `197–254 ms` 降至 `96.57 ms` |
| **40 MiB 二进制 `touch` 未改内容**（Run 1 → Run 2） | `126.99 → 52.78 ms` | `184.87 → 85.10 ms` | **1.61× faster**（64-bit `EntryStat` + `TXWC` v2 跳过重复哈希） |
| **40 MiB 二进制 1-byte 修改** | `87.99 ms` | `178.93 ms` | **2.03× faster**（64 KiB 流式 SHA-1，`O(1)` 内存） |
| **10,000 文件单目录（`mega/`）** | `90.57 ms`（warm）/ `98.17 ms`（cold） | `86.23 ms` | Win32 零依赖 `fs_enum_win` + 4 桶 `ignore_compiled` + `CacheTreeNode`/`UntrackedCache` |

### 3. 微基准实测（`taxis bench -m 5`, `release` 配置 — 历史基准参考）
| 指标 | Linux 实测 | Windows 实测 | 说明 |
| :--- | :---: | :---: | :--- |
| `corrected_commit_date_cutoff_o1` | `1 ns` | `< 1 ns` | CCD v2 标量负向快速否定比较 |
| `bloom_filter_path_query` | `16 ns` | `16 ns` | 256-bit 路径 Bloom 单次查询 |
| `buffer_pool_thread_local_freelist` | `6 ns` | `16 ns` | 线程局部 `PageBufferPool` 复用 |
| `byte_lru_cache_budget_eviction` | `48 ns` | `55 ns` | 字节预算 LRU 写入/淘汰（历史微基准条目） |
| `elias_fano_random_access_32k` | `8 ns` | `8 ns` | 32K 序列随机访问 |
| `pack_window_reader_64k_lru` | `72 ns` | `166 ns` | 64KB 窗口分片读取 |
| `odb_router_packed_cold_read` | `485 ns` | `684 ns` | Pack 路由冷读 |
| `canonical_tree_diff_streaming` | `739 ns` | `814 ns` | 规范树流式差分 |
| `myers_diff_swar_tokens` | `1.28 µs` | `1.73 µs` | 词元化差分 |
| `dag_walker_merge_base_deep_history` | `3.44 µs` | `3.03 µs` | 深历史最近公共祖先 |
| `commit_message_guard_full` | `19.80 µs` | `20.04 µs` | 提交信息结构与禁词守卫 |

### 4. 5,000 文件纯原生 `.taxis/` CLI 实测（Linux `/tmp`, `release` 默认全特性 — 历史 Linux 参考）
在 `taxis init --dev` 新建仓库写入 5,000 个 `.rs` 文件（50 目录 × 100 文件）后的真实 CLI 进程端到端耗时（读命令取 5 次中位数，历史 Linux 参考）：
- `taxis add .`（5,000 文件首次冷暂存）：`157.31 ms`
- `taxis commit`（5,000 文件首次提交）：`107.53 ms`
- `taxis ls-files`（从 `repo.txc` `INDX` 读取 5,000 条记录）：`7.62 ms`
- `taxis status`（干净工作树全扫描）：`28.12 ms`；`taxis status -uno`（1 脏文件）：`25.65 ms`
- `taxis diff --stat`（1 脏文件 / 5,000 文件）：`25.02 ms`
- `taxis commit`（单文件增量提交）：`36.45 ms`
- `taxis worktree add wt-slice --mode virtual --scope pkg_00/`：`5.23 ms`
- `.taxis/` 落盘条目：仅含 `.taxis-policy.{seal,txp}`、`diagnostics`、`journal`、`objects`、`provenance.json`、`repo.txc`、`repo.txc.lock`（零 `.git` 布局文件）。

### 5. 单串行 E2E 夹具对比口径说明（`src/bench/e2e/`）
- 该套件使用 `6` 文件 / `23` 对象（`58 KB`）的确定性小规模夹具，对比 **系统 `git clone` 外部子进程全量检出** 与 **Taxis 进程内库调用原位解析 + 内存稀疏树挂载（不落盘工作树文件）**；因此其 `20 ms vs 272 ms`、`0 KB 物理工作树写入` 等指标反映的是「进程内虚拟挂载 vs 子进程物理检出」的机制差异，不可直接外推为同口径完整检出的倍速。详见 [`10-single-threaded-e2e-benchmark-and-progressive-projection.md`](10-single-threaded-e2e-benchmark-and-progressive-projection.md)。

### 6. SIMD 内核与高级差分微基准实测（`taxis bench --simd`, `release` 配置）
在支持 `AVX2 / SSE4.2 / PCLMULQDQ / SSSE3` 的 x86_64 宿主上执行 `taxis bench --simd` 的实测结果（详情参见 [`19-simd-kernels-advanced-diff-and-dod-architecture.md`](19-simd-kernels-advanced-diff-and-dod-architecture.md)）：

| 指标 | 单次延迟 | 吞吐 / 负载说明 |
| :--- | :---: | :--- |
| `crc32c_64k_simd` | `2.43 us/op` | `26.92 GB/s`（64 KiB PCLMULQDQ + SSE4.2 折叠校验） |
| `text_stats_64k_simd` | `3.97 us/op` | `16.49 GB/s`（64 KiB AVX2 文本统计/换行/NUL 扫描） |
| `common_prefix_64k_simd` | `1.39 us/op` | `47.07 GB/s`（64 KiB AVX2 公共前缀匹配） |
| `diff_10k_lines_single_edit` | `19.58 us/op` | 10,000 行单处编辑自适应差分（SIMD 公共边剪枝 + 按需行表） |
| `diff_256_lines_bit_parallel_wide` | `3.41 us/op` | 256 行宽字位并行 Myers 差分 |
| `diff_moved_150_lines_agent_compact` | `50.76 us/op` | `moved_blocks=1, inner_edits=1`（150 行移动块检测与内联差分） |
| `secrets_scan_clean_1mb_teddy` | `1.06 ms/op` | `991.02 MB/s`（1 MiB 干净源码，10 前缀 `TeddyPrefilter`，0 命中） |
| `flat_indx_5k_zero_copy` | `740.26 us/op` | 5,000 条目、550 KB `INDX` 零拷贝借用视图解析遍历 |
