# Fractal Git 目录职责规范与全域扩展指引 (Directory Specification)

> **模块定位**：`fractal-git` 全域内核子系统与上层编排物理目录职责总规与单向依赖指针
> **设计参考**：参考 `gitoxide` 的分层模块划分思路，但在本仓以**独立纯 Rust 10-crate 实现**（无 `gix-*` 依赖、`crate-type = ["rlib"]`）
> **设计原则**：高内聚、单向无环依赖（DAG）、算法/缓冲池/索引正交解耦、原生 `.taxis/` 布局与 Git 二进制数据协议边界清晰隔离
> **关联总览**：[`docs/README.md`](README.md) · [`docs/ARCHITECTURE.md`](ARCHITECTURE.md) · [`15-generalized-taxonomy-hooks-and-loose-object-model.md`](15-generalized-taxonomy-hooks-and-loose-object-model.md) · [`16-large-tree-worktree-engine-and-fsmonitor.md`](16-large-tree-worktree-engine-and-fsmonitor.md) · [`17-dag-revset-sieve-cache-and-distribution-guide.md`](17-dag-revset-sieve-cache-and-distribution-guide.md) · [`18-developer-and-agent-operations-handbook.md`](18-developer-and-agent-operations-handbook.md) · [`19-simd-kernels-advanced-diff-and-dod-architecture.md`](19-simd-kernels-advanced-diff-and-dod-architecture.md)

---

## 1. 内核分层子系统矩阵 (Kernel Subsystem Matrix)

| 目录路径 | 角色定位 | 核心职责与真实实现边界 | 允许依赖 | 严禁反向依赖 |
| :--- | :---: | :--- | :--- | :--- |
| **`crates/fg-core/`** | 领域核心基石 (L0) | 多哈希 `Oid`（SHA-1 / SHA-256 / SM3）、SM3 / HMAC-SM3 密码原语（`crypto/`）、64 KiB 3 模式流式 SHA-1（`models/streaming_hash.rs`）、纯 Rust `std::arch` 运行时调度 `simd/`（`CpuCaps`、PCLMULQDQ+SSE4.2/AArch64 `crc` `crc32c`、AVX2/SSE2 + SWAR/标量 `cmp` / `text`、10 前缀 `TeddyPrefilter`）、严格 `TXPF v4` 策略模型（`hygiene_profile.rs`、`file_taxonomy/`、`custom_hook/`、`log_retention.rs`、`repo_mode.rs`）、领域错误与类型模型（`GitSignature`, `ElevationAttestation`, `AuditRecord`, `quality_evidence` v1 零外部依赖校验器 `quality_validator`）以及核心抽象 Trait（`OdbStore`, `RefStore`, `GateVerifier`, `WorktreeReclaimer`）。 | 基础错误与序列化库 | 严禁依赖任何具体存储、算法或上层 Crate |
| **`crates/fg-object/`** | Git 数据协议对象编解码 (L1) | Git 对象二进制编解码（`GitBlob`, `GitTree`, `GitCommit`, `GitTag`, `FileMode`）、零拷贝借用视图（`GitTreeRef`, `GitTreeIter::remaining_len`, `GitCommitRef`）与目录尾斜杠规范排序（经 57 项系统 `git` 向量对拍验证）。 | `fg-core`, `sha1`, `flate2` | 严禁依赖拓扑、网络、存储引擎或进程调用 |
| **`crates/fg-index/`** | 内存索引树与配置解析 (L1) | 内存虚拟树组装（`InMemoryIndexTree`, `lockless_tree.rs`）、64 位 `IndexEntry` / `EntryStat`（`entry.rs`）、四阶段冲突槽（`ConflictStageSlot`）、配置解析与格式化（`RepoConfig::load_global_only`）、空规则 `O(1)` 快速短路与 4 桶编译忽略索引（`IgnoreMatcher`, `ignore_compiled.rs`）、零依赖 Win32 快速目录枚举（`fs_enum.rs`, `fs_enum_win.rs`）、目录树缓存（`cache_tree.rs`）、未跟踪目录缓存（`untracked_cache.rs`）、`worktree.txw`（`TXWC` v2 热侧车，`worktree_cache.rs`）、属性（`Attributes`）、脏区守卫与子模块清单解析。**不含旧 DIRC 二进制索引编解码器与 `virtual_inode`**。 | `fg-core`, `fg-object` | 严禁依赖底层网络传输或业务调度 |
| **`crates/fg-algorithms/`** | 纯算法与数学算子库 (L1) | FastCDC 变长分块与 `apply_edits` 局部重分块、三方合并（`ThreeWayMerge`、移动感知嫁接 `merge/text_merge_moves.rs`）、流式树差分（`TreeDiff`）、自适应高级差分（`diff/advanced.rs` `AdvancedDiffEngine`：64/256 位位并行 Myers + Histogram、行内词元差分、移动块检测 `moved_blocks`、可选 `wasm` 导出 `wasm_api.rs`）与 SWAR/Myers/Histogram 补丁生成、统一 `CcdIndex` 单调校正日期与 DAG 遍历（`traverse/corrected_date_index.rs`, `DagWalker`）、扁平 CSR + `RoaringBitmap` Revset 查询引擎（`query/revset_csr.rs`, `revset.rs`）、Elias-Fano 压缩、SpacePlan 离散磁盘水位仿真、移动守恒 5D 有效代码统计（`eloc_5d` + `eloc_5d_moves.rs`）与 Fossil Delta 匹配。 | `fg-core`, `fg-object`, `sha1` | 严禁包含物理文件读写或业务状态 |
| **`crates/fg-pools/`** | 缓冲复用与缓存管控 (L2) | 线程局部 3 档缓冲复用池（`PageBufferPool`, `PooledBuffer`）、16 分片抗扫描 SIEVE 缓存（`ShardedSieveCache`, `SieveRingCache`, `sieve_ring.rs`）、带字节预算上限的 LRU 缓存（`ByteLruCache`）与无锁原子游标 morsel 并行调度池（`morsel_pool.rs`：`try_run_morsel_parallel`, `run_morsel_parallel`, `map_morsel_parallel`）。**已退役历史 `object_pool`/`sandbox_pool`/`worktree_pool`**，不含虚拟工作区槽位管理。 | `fg-core`, `fg-object`, `parking_lot` | 严禁侵入策略守卫、业务调度或传输协议 |
| **`crates/fg-native/`** | Taxis 原生容器与仓库布局 (L2) | TAXC v2 分节二进制容器（Header / Section Table / CRC32C / 8 字节对齐、`ContainerFileLock::acquire` 与非阻塞 `try_acquire`、持锁单锁 `SectionTxn` 原子事务 `mutate_sections_atomic` / `try_mutate_sections_atomic`、`IndxSection::into_entries` 及零反序列化 `FlatIndxView`/`FlatIndxEntryRef` `sections/indx_flat.rs`）、`8` 类必选原生节（`META`/`HEAD`/`REFS`/`INDX`/`CONF`/`OPLG`/`PROM`/`WKTR` 含 `worktree_record_ext.rs` v1/v2 锁元数据）与 `2` 类可选节（`IDMP`/`WKFL`）、严格 `TXPF v4` 加密策略保险箱（`policy_vault/`：`.taxis-policy.{txp,seal}`，v2/v3 已退役，`RepoMode::Normal` 为 opt-in vault）、原生仓库布局（`RepoLayout`，**零 `.taxis/.git` 哨兵文件**）、Windows junction 与仓库标识。**不持有任何 Git 线协议或目录布局知识**。 | `fg-core`, `sha1`, `getrandom` | 严禁依赖对象编解码、传输协议或 CLI 交互 |
| **`crates/fg-storage/`** | 内容寻址存储与原位引擎 (L2) | 由 `ShardedSieveCache` 统一驱动的松散对象库（`LooseOdb` 原子写入 `.taxis/objects/`）、Packfile（`PackFile`, `PackWindowReader`）、IDX/MIDX 索引读写与路由（`OdbRouter`）、CommitGraph（`CGPH`）、崩溃恢复预写日志（`WalJournal`）、JJ 风格结构化操作日志与 7d/14d 分层磁盘 GC（`log_gc/`，含 ±3d 异常固定）、提交物化器（`CommitMaterializer`）、低磁盘分片重打包（`RepackEngine`）与 TIPSE 原位解压/Bundle 消费（`in_place/`）。**已移除 `cas_backend`/`cas_bridge`/`delta_codec`/`projection/**`**。 | `fg-core`, `fg-object`, `fg-index`, `fg-algorithms`, `fg-pools`, `fg-native` | 严禁依赖传输层协议或 CLI 交互 |
| **`crates/fg-topology/`** | 五层分形拓扑与审计账本 (L3) | 严格五层 D/F 安全分支文法（`main` / `integration` / `cell/<c>/main` / `cell/<c>/card/<k>/main` / `.../sub/<a>`，拒绝四段旧卡片）、基于 `repo.txc` 的统一引用读写（`DiskRefStore` + `native_refs.rs`）、无工作树分形审计树物化（`audit_tree/`）、合并合法性断言（`TopologyVerifier`）、黑板租约（`DiskBlackboardStore`）、操作日志、晋级账本、HMAC-SM3 提权鉴权（`authorizer.rs`）、检疫隔离、线性里程碑归约（`HierarchicalHistoryRollup`）、欧氏 5D 流形度量（`manifold.rs`）与紧凑遥测链（`refs_protection.rs` 提供尽力而为的只读/`chattr +a` 保护）。 | `fg-core`, `fg-native`, `serde`, `chrono` | 严禁直接依赖对象编码或 CLI 交互 |
| **`crates/fg-transport/`** | 数据传输与本地 IPC 协议栈 (L3) | 4 字节长度前缀本地守护进程 14 消息 IPC 编解码（`IpcCodec`, `IpcMessage`，含 `QueryFsMonitorDirty` / `FsMonitorDirtyReply`）与标准 Git Smart Protocol v2（`PacketLine` 编解码、`ls-refs`/`fetch`/`push` 协商）；不含 `MockTransport` 生产测试桩。 | `fg-core`, `fg-object`, `fg-topology` | 严禁侵入存储物理层与代码审查逻辑 |
| **`crates/fg-gate/`** | 静态预审门禁与策略守卫 (L3) | 协议层准入拦截（`PreReceiveGuard`）、三层 16 阶段 `HookPipeline`（`hook.rs`, `hook_dispatch*.rs`）、四档三态分形投影配额与 `--exclude` 子集校验（`QuotaGovernor`）、不可被 `--no-verify` 跳过的 `WorktreeScopeHook`、零 TOCTOU `HookContext::staged_blobs` 钩子审计、分档差异包络（`DiffBoundsGovernor::evaluate_for_tier`）、分支守卫与加密策略下限（`branch_guard/`, `policy_floor.rs`）、TKCV 词法引擎（`verifier/lexical.rs`）、`audit_engine/`（Oxc JS/TS `oxc_ts_experts/`、Rust `syn` AST `rust_visitor.rs`/`rust_visit_impl.rs`、10 前缀 `TeddyPrefilter` + Aho-Corasick + RHS 快拒 + 延后白名单 + 香农熵密钥扫描 `secrets.rs`/`secrets_rules.rs`、有界 Shell 污点 `shell_taint.rs`/`shell_taint_operands.rs`）、IKCE 与贝叶斯信用控制器。**已移除 `.git/hooks/*` 外部壳钩子桥接**。 | `fg-core`, `fg-object`, `fg-topology` | 严禁依赖传输层实现细节或物理存储底层 |
| **`src/lib.rs` (根)** | 统一 Rust 门面 (`rlib`) | 工作区根 Rust 库入口，重导出核心子系统供 `taxis` 二进制与 Rust 集成测试使用（不导出 C ABI 或 N-API `cdylib`）。 | 全量 `crates/fg-*` | — |
| **`src/bench.rs` & `src/bench/`** | 基准性能评测套件 | `19` 项 `TB-REGRESSION` 微基准套件（`src/bench.rs`）与单串行 E2E 夹具评测流水线（`src/bench/e2e/`，受 `bench` 特性控制）。 | `fg-core`, `fg-storage`, `fg-algorithms`, `fg-index`, `fg-topology` | 严禁在基准热路径引入非受控 I/O 干扰 |
| **`src/bin/taxis.rs`** | 原生 CLI 二进制 | 通过 `taxis_cmd/registry_{early,middle,late}.rs` 与 `dispatch.rs` 注册分发 `104` 个原生子命令，主工作区读写 `.taxis/repo.txc`，链接工作树隔离于 `projections/<wt_id>/{HEAD,index.txi,workflow.txw,cache/worktree.txw}`（`workflow_state.rs`/`worktree_lifecycle*.rs`/`repo_view*.rs`），状态与大目录扫描依托 `status_sidecar*.rs`、`status_walk*.rs`、`status_walk_pool.rs`、`daemon_fsmonitor*.rs` 与 `DaemonHotCaches`（`daemon_hot_cache.rs`），高级差分与 SIMD 评测由 `diff_advanced_render.rs` 与 `bench_simd.rs` 驱动，`list_files.rs` 走主仓 `FlatIndxView` 零拷贝快路径，`unarchive.rs --to-odb` 经 `UnarchiveHookInput.staged_blobs` 执行零 TOCTOU ODB 审计，Layer 2 自定义钩子由 `custom_hook_{runner,exec,proc}.rs` 执行，结构化日志与 GC 由 `operation_structured.rs` / `diagnostics_log_gc.rs` 管理，策略管理收敛于 `policy/{hygiene_actions,hook_actions,hook_parse,ext_actions,limit_actions,taxonomy_actions}.rs`，`verify --exec` 绑定进程树隔离（`verify_exec_job.rs`），`audit ingest`（`audit_cmd/{ingest_cmd,ingest_seal}.rs`）摄入 Ring 1 证据，已退役命令闭环失败。 | 全量 `crates/fg-*`, `serde_json` | 严禁反向被底层内核子系统依赖 |
| **`ts/`** | TypeScript 编排与契约桥 | 五层分工：`client/`、`vfs/`、`tui/`、`orchestration/`（`evaluateBranchVariants`）、`cli/`（五层分支解析）与 `quality/`（v1 证据校验与签名字节），并与上层 `auto-refactor/src/core/praxis/` 的 `TaxisWorktreeBackend` 与 `taxis-audit-bridge.ts` 协同对接。 | 顶层契约与已生成 schema | 严禁假定存在未发布的 N-API 原生扩展 |
| **`scripts/`** | 工程构建与门禁脚本 | 跨平台构建（`ps1/build.ps1`、`ps1/build-dist.ps1 -Variant all` CRLF / `sh/build.sh` LF）、五级审查（`audit-taxis.{ps1,sh}`）与 Node 静态/对等校验脚本（`scripts/common/`）。 | 外部编译器工具链 | 严禁硬编码绝对路径或 Windows 盘符 |
| **`tests/`** | Rust 与 TS 回归测试套件 | Rust 集成与对抗测试（`tests/rust/`，125 个 `.rs` 测试文件，临时沙箱统一收口至 `target/test_tmp/`）与 TypeScript 回归测试（`tests/ts/`）。 | 被测项目各模块 | 严禁生产代码反向依赖测试夹具 |

---

## 2. 单向依赖拓扑流向图 (Kernel Subsystems Dependency Flow)

系统内部执行**单向无环依赖（DAG）**，由原生纯 Rust 自审子命令 [`src/bin/taxis_cmd/audit_cmd/kernel_topology.rs`](../src/bin/taxis_cmd/audit_cmd/kernel_topology.rs)（`taxis audit kernel --topology --boundary`）静态守护（已移除旧 JS 内核审计脚本）：

```mermaid
flowchart TD
  subgraph TS_LAYER["TypeScript 编排、质量校验与客户端层"]
    CLIENT["ts/client/ (Praxis SDK 客户端)"]
    VFS["ts/vfs/ (LayerVFS 适配器)"]
    TUI["ts/tui/ (终端图谱渲染)"]
    ORCH["ts/orchestration/ (变体评估)"]
    CLI["ts/cli/ (五层分支解析)"]
    QUAL["ts/quality/ (v1 证据 schema 校验)"]
    TS_FACADE["ts/index.ts (统一 TS 门面)"]
    CLIENT --> TS_FACADE
    VFS --> TS_FACADE
    TUI --> CLI --> ORCH --> TS_FACADE
    QUAL --> TS_FACADE
  end

  subgraph ROOT_RUST["Rust 根门面与 CLI (rlib + taxis bin)"]
    ROOT_LIB["fractal-git/src/lib.rs & src/bin/taxis.rs"]
  end

  subgraph LAYER_TOP["L3: 协议、门禁与拓扑层"]
    TRANSPORT["fg-transport (Smart Protocol v2 / 14 消息本地 IPC)"]
    GATE["fg-gate (3 层 HookPipeline / TKCV / audit_engine / IKCE / PolicyFloor)"]
    TOPOLOGY["fg-topology (5 层文法 / native_refs / 租约 / 检疫 / 审计归约)"]
  end

  subgraph LAYER_STORAGE["L2: 存储、原生容器与缓冲池层"]
    STORAGE["fg-storage (ShardedSieve ODB / IDX-MIDX / WAL / log_gc / TIPSE)"]
    NATIVE["fg-native (TAXC v2 容器 / FlatIndxView / ContainerFileLock / TXPF v4 PolicyVault)"]
    POOLS["fg-pools (PageBufferPool / ShardedSieveCache / ByteLruCache / morsel_pool)"]
  end

  subgraph LAYER_LEAF["L1/L0: 内存索引、纯算法、对象编解码与领域核心"]
    INDEX["fg-index (InMemoryIndexTree / 64-bit EntryStat / 4-Bucket Ignore / fs_enum / TXWC v2)"]
    ALGO["fg-algorithms (FastCDC / Move-Aware Merge / AdvancedDiff+wasm / CcdIndex / revset_csr / SpacePlan)"]
    OBJECT["fg-object (Blob / Tree / Commit / Tag / Borrowed Views)"]
    CORE["fg-core (Multi-Hash Oid / SM3 / simd / streaming_hash / TXPF v4 Models / Traits)"]
  end

  ROOT_LIB ==> TRANSPORT
  ROOT_LIB ==> GATE
  ROOT_LIB ==> STORAGE
  ROOT_LIB ==> NATIVE
  ROOT_LIB ==> TOPOLOGY
  ROOT_LIB ==> INDEX

  TRANSPORT --> GATE --> TOPOLOGY
  TRANSPORT --> OBJECT
  GATE --> OBJECT
  GATE --> TOPOLOGY
  TOPOLOGY --> NATIVE
  TOPOLOGY --> CORE

  STORAGE --> NATIVE
  STORAGE --> INDEX
  STORAGE --> POOLS
  STORAGE --> ALGO
  STORAGE --> OBJECT
  STORAGE --> CORE

  NATIVE --> CORE
  INDEX --> OBJECT
  INDEX --> CORE
  POOLS --> OBJECT
  POOLS --> CORE
  ALGO --> CORE
  OBJECT --> CORE
```

---

## 3. 后续扩展放置规范 (Extension & Contribution Guide)

### 3.1 场景 A：新增算法算子
- **归属位置**：`crates/fg-algorithms/src/<category>/<algorithm_name>.rs`
- **契约要求**：纯内存无状态函数，输入为只读切片或结构化引用，严禁文件 I/O 或全局锁，遵守 `FGT-PRF-001` 循环零瞬态堆分配。

### 3.2 场景 B：新增内存索引策略或配置解析
- **归属位置**：`crates/fg-index/src/<strategy_name>.rs`
- **契约要求**：在内存中维护纯数据结构，持久化索引状态统一经 `fg-native` `INDX` 节写入 `.taxis/repo.txc`，严禁重新引入 `.git/index` DIRC 编解码器。

### 3.3 场景 C：新增内存缓冲与缓存池
- **归属位置**：`crates/fg-pools/src/<pool_name>.rs`
- **契约要求**：必须声明显式容量/字节上限，避免高频路径重复堆分配，严禁混入策略配额或工作树业务逻辑。

### 3.4 场景 D：新增存储后端或对象索引格式
- **归属位置**：`crates/fg-storage/src/backends/<backend_name>.rs`
- **契约要求**：实现 `fg-core::traits::OdbStore` 或只读路由接口，遵守原子写入（临时文件 + `fsync` + 原子重命名）与溢出检查（`checked_add`）。

### 3.5 场景 E：新增传输协议或本地 IPC 命令
- **归属位置**：`crates/fg-transport/src/<protocol_name>.rs`
- **契约要求**：引用变更必须经 `fg-gate::PreReceiveGuard` 校验，严禁在生产库中放入测试桩（如 `MockTransport`）或空操作回环回退。

### 3.6 场景 F：新增静态检查规则或变异算子
- **归属位置**：
  - 静态规则：`crates/fg-gate/src/verifier/` 或 `crates/fg-gate/src/audit_engine/`
  - 变异候选：`crates/fg-gate/src/canary/`
- **契约要求**：如实区分「静态候选/启发式诊断」与「经真实执行适配器采集的实测证据」，禁止将静态扫描结果伪装为实测覆盖率或变异击杀率。

### 3.7 场景 G：新增安全策略、配额风控与检疫策略
- **归属位置**：`crates/fg-gate/src/<governor_name>.rs`
- **契约要求**：集中在 `fg-gate`，触发检疫隔离时与 `fg-topology` 状态机及 `.taxis/quarantine/` 联动。

### 3.8 场景 H：新增 CLI 子命令
- **归属位置**：`src/bin/taxis_cmd/<subcommand>.rs`，并在 `registry_{early,middle,late}.rs` 注册
- **契约要求**：所有元数据读写必须收敛于 `.taxis/repo.txc`（严禁生成松散 `HEAD`/`refs`/`index`/`config` 文件）；未实现或已退役子命令必须闭环拒绝，严禁静默转交系统 `git`。

### 3.9 场景 I：新增基准评测维度
- **归属位置**：`src/bench/` 或 `src/bench/e2e/`
- **契约要求**：明确声明测量规模、单核/并发口径与是否包含进程启动/物理写盘开销，并接入 `TB-REGRESSION` 容差校验。

### 3.10 场景 J：新增测试沙箱与临时工作区夹具
- **归属位置**：`fractal-git/target/test_tmp/<suite>/`（通过 `tests/rust/support/cli_harness.rs` 或 crate 本地 RAII 守卫分配）
- **契约要求**：临时目录由 RAII `Drop` 守卫在成功退出时自动回收，严禁写入 monorepo 根目录 `tmp/`。

---

## 4. 内核准入清单（What Belongs Inside vs. Outside the Kernel）

1. **必须进内核（`crates/fg-*`）**：
   - 对象与压缩存储原语、紧凑索引与增量持久化（`.taxis/repo.txc` / TAXC v2 / WAL / Pack / MIDX / CommitGraph）。
   - 分形命名空间模型、工作树投影租约/作用域与不可绕过提交契约门禁（AST / TKCV / ELOC / DiffBounds / CommitGuard）。
   - 纯 Rust 轻量可审计算法（熵值评估 `fg-core::math`、周期图 Tarjan SCC 分析、Varint / 后验统计）。
2. **严禁进内核（留在外围层 `src/`、`ts/`、`scripts/`）**：
   - 终端参数解析、色彩输出、人类可读报告组装与多维度审计聚合（`src/bin/taxis_cmd/`、`src/audit_runner/`）。
   - 性能基准测试套件与夹具（`src/bench*`，强制经 `bench` feature 隔离并在 `dist-ast` / `dist-slim` 中裁剪）。
   - 宿主仓特定策略、编辑器扩展适配与仓库自动化脚本（`ts/`、`scripts/`，宿主个性化阈值通过 `.taxis-policy.txp` 下发）。
   - 跨仓 `path = "../../..."` 外部工作区 crate 依赖（由 `taxis audit kernel --topology` 强制阻断）。
