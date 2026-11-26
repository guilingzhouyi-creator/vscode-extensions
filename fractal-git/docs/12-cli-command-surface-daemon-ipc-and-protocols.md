# 12. Taxis CLI 命令面、常驻守护进程 IPC 与协议边界规约

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`src/bin/taxis.rs`](../src/bin/taxis.rs)、[`src/bin/taxis_cmd/registry.rs`](../src/bin/taxis_cmd/registry.rs)、[`registry_{early,middle,late}.rs`](../src/bin/taxis_cmd/registry_early.rs)、[`crates/fg-transport/src/ipc.rs`](../crates/fg-transport/src/ipc.rs)、[`src/bin/taxis_cmd/daemon_runtime.rs`](../src/bin/taxis_cmd/daemon_runtime.rs)、[`src/bin/taxis_cmd/daemon_persistent.rs`](../src/bin/taxis_cmd/daemon_persistent.rs)、[`src/bin/taxis_cmd/daemon_fsmonitor.rs`](../src/bin/taxis_cmd/daemon_fsmonitor.rs)、[`src/bin/taxis_cmd/status_sidecar.rs`](../src/bin/taxis_cmd/status_sidecar.rs)、[`crates/fg-pools/src/sieve_sharded.rs`](../crates/fg-pools/src/sieve_sharded.rs)、[`crates/fg-storage/src/backends/odb_router.rs`](../crates/fg-storage/src/backends/odb_router.rs)、[`ts/native-binding.ts`](../ts/native-binding.ts)、[`ts/client/praxis-client.ts`](../ts/client/praxis-client.ts)
> **关联规约**：[`15-generalized-taxonomy-hooks-and-loose-object-model.md`](15-generalized-taxonomy-hooks-and-loose-object-model.md)、[`16-large-tree-worktree-engine-and-fsmonitor.md`](16-large-tree-worktree-engine-and-fsmonitor.md)、[`17-dag-revset-sieve-cache-and-distribution-guide.md`](17-dag-revset-sieve-cache-and-distribution-guide.md)、[`18-developer-and-agent-operations-handbook.md`](18-developer-and-agent-operations-handbook.md)、[`19-simd-kernels-advanced-diff-and-dod-architecture.md`](19-simd-kernels-advanced-diff-and-dod-architecture.md)
> **领域治理规则**：`FGT-COR-001`、`FGT-PRF-001`、`FGT-TRN-001`、`FGT-OBJ-001`、`FGT-STO-001`

---

## 1. 活跃 CLI 子命令表（编译期静态组装，共 104 项）

`src/bin/taxis_cmd/registry.rs` 在编译期将 `registry_early`（33）、`registry_middle`（33）与 `registry_late`（38）拼接为 `&'static [CommandSpec]` 零堆分配分派表（96 项始终启用 + 8 项受 Cargo feature 门控）。`--help`、命令分派与未实现拒绝提示共用同一真源。

| 功能域 | 活跃子命令与别名（括号内为简写/别名） | 编译特性开关 |
| :--- | :--- | :--- |
| **仓库生命周期与布局** | `init` (`--mode normal|strict`), `doctor`, `relocate`, `install`, `uninstall`, `policy` (`init`/`status`/`show`/`ext`/`hygiene`/`hook`/`log-gc`/`limits`/`check`), `config` (`cfg`), `version` (`-v`/`--version`), `help` (`-h`/`--help`), `diagnostics` (`diag`: `status`/`path`/`tail`/`timeline`/`anomalies`/`gc`/`config`) | 始终启用 |
| **工作区与暂存区（`INDX`）** | `status` (`st`, `-uno`/`-unormal`/`-uall`/`--porcelain=v2`/`-- <pathspec>`), `add`, `rm`, `mv`, `restore`, `diff` (`di`, `--detect-moves`/`--word-diff`/`--format agent-compact|ast-summary`), `ls-files` (`FlatIndxView` 零拷贝快路径), `check-ignore`, `clean`, `stash`, `apply`, `vfs` (`read`/`list`/`stat`/`grep`/`write`/`edit`/`rm`/`diff`/`flush`/`clear`/`sessions`) | 始终启用 |
| **提交、分支与历史重写** | `commit` (`ci`), `branch` (`br`), `checkout` (`co`), `switch` (`sw`), `merge` (`mg`, 含 `merge.allowlww` 非源码 `.taxis-lww`), `reset`, `rebase` (`rb`), `cherry-pick` (`cp`), `revert`, `tag`, `checkpoint` (`ckpt`: `save`/`list`/`fork`/`rewind`/`diff`/`promote`) | 始终启用 |
| **历史查询与差异分析** | `log` (`lg`), `show` (`sh`), `view`, `rev-list`, `rev-parse`, `merge-base`, `reflog`, `grep`, `shortlog`, `describe`, `blame`, `bisect`, `range-diff`, `cherry`, `patch-id`, `name-rev`, `changed` | 始终启用 |
| **Git 数据协议底层管道** | `hash-object`, `cat-file`, `ls-tree`, `mktree`, `write-tree`, `read-tree`, `commit-tree`, `update-index`, `mktag`, `verify-commit`, `verify-tag`, `merge-tree`, `show-ref`, `for-each-ref`, `update-ref`, `symbolic-ref`, `bundle`, `repack` (`pack-objects`), `unpack-objects`, `index-pack`, `multi-pack-index` (`midx`), `commit-graph`, `count-objects`, `gc` (`--prune-cache`), `prune`, `fsck`, `maintenance` | 始终启用 |
| **分形工作树、种子、租约与操作日志** | `worktree` (`wt`, 含 `add`/`--seed-mount`/`list`/`lock`/`unlock`/`remove --recycle`/`reslice`/`prune`), `seed` (`create`/`list`/`mount`/`prune`), `reclaim`, `blackboard` (`bb`), `project` (`pj`), `submodule` (`sub`), `operation` (`op`, `[log] [--anomalies] [--compact] [--limit <N>]`), `undo`, `topology` (`topo`) | 始终启用 |
| **门禁、晋级与审计检疫** | `verify` (`gate`/`check`, `--exec` 绑定 [`verify_exec_job.rs`](../src/bin/taxis_cmd/verify_exec_job.rs) 进程树隔离), `gate-slice` (`slice-gate`), `authority` (`auth`), `promotion` (`pm`/`promo`), `quality` (`trace`), `audit` (`aud`, 8 项子命令: `status`/`pause`/`resume`/`latest`/`trace`/`run`/`ingest`/`kernel`), `quarantine` (`quar`), `daemon` (`serve`, 含 `ShardedSieveCache` 与 OS FSMonitor), `preflight`, `schema` (`--calls [--group]`) | 始终启用 |
| **远端同步与克隆** | `clone`, `remote`, `fetch`, `push`, `pull` | `feature = "network"`（默认开启） |
| **原位归档（TIPSE）** | `archive`, `unarchive` (`extract`) | `feature = "archive"`（默认开启） |
| **性能微基准** | `bench` (`benchmark`)（含 `--simd`、`--cache` 与 `--e2e --native` / `--native-only`） | `feature = "bench"`（按需开启，默认关闭） |

### 1.2 全局日志门控、4 级状态引擎与统一分片 SIEVE 热路径
- **显式日志分级门控（`taxis --log-level <trace|debug|info|warn|error|off>`）**：[`src/bin/taxis.rs`](../src/bin/taxis.rs) 解析 `--log-level`（优先于 `TAXIS_LOG_LEVEL` / `TAXIS_LOG`）并配置 [`crates/fg-core/src/diagnostics.rs`](../crates/fg-core/src/diagnostics.rs) 的原子 `LogLevel` 阈值，被过滤记录在格式化之前直接短路，消除默认路径上的诊断堆分配开销。
- **统一 16 分片抗扫描 SIEVE 缓存（`ShardedSieveCache`）与对象读取**：[`ShardedSieveCache`](../crates/fg-pools/src/sieve_sharded.rs) 统一接入 [`OdbRouter`](../crates/fg-storage/src/backends/odb_router.rs)、[`LooseOdb`](../crates/fg-storage/src/loose.rs)、[`PackFile`](../crates/fg-storage/src/backends/pack_file.rs)（含 [`pack_inflate_cache.rs`](../crates/fg-storage/src/backends/pack_inflate_cache.rs)）以及守护进程 [`DaemonHotCaches`](../src/bin/taxis_cmd/daemon_hot_cache.rs)（小 Blob 64 MiB + 预检树 16 MiB），读命中走共享读锁与 `AtomicBool` 标记；`OdbRouter` 按 `MultiPackIndex` (MIDX) $\to$ pack `.idx` $\to$ 256-bit `loose_shard_mask` 过滤松散对象查询；[`PackWindowReader`](../crates/fg-storage/src/backends/pack_window.rs) 使用 16 槽 64 KiB LRU 窗口缓存并在磁盘读取前释放锁。
- **零拷贝树遍历与增量物化**：[`GitTreeRef<'a>`](../crates/fg-object/src/borrowed.rs)（含 `GitTreeIter::remaining_len`）提供零拷贝树条目游标支撑规范树差分与三路合并热路径；[`CommitMaterializer`（`IncrementalTreeBuilder`）](../crates/fg-storage/src/commit_materializer.rs) 基于父提交树增量物化脏子树，未修改目录直接沿用既有树 OID。
- **4 级工作树状态引擎与流式哈希**：[`RepoView`](../src/bin/taxis_cmd/repo_view.rs) 通过 [`CachedTaxcState`](../src/bin/taxis_cmd/repo_view_cache.rs) 会话内单次读取 `repo.txc` 并暴露 `RepoView::index_cow` / `object_shared`；[`status_collect.rs`](../src/bin/taxis_cmd/status_collect.rs) 与 [`status_sidecar.rs`](../src/bin/taxis_cmd/status_sidecar.rs) 协同执行 4 级流水线：
  1. **Tier 0（OS FSMonitor 增量快路）**：通过 [`try_query_daemon_fsmonitor`](../src/bin/taxis_cmd/daemon_cli_bridge.rs) 向守护进程请求脏路径/脏目录，仅对变更路径执行 `stat` 与受影响 `UNTR` 目录重扫；
  2. **Tier 1（`worktree.txw` `TREE` / `UNTR` 热侧车）**：绑定 `INDX` 32B SM3 指纹的 [`WorktreeSidecarCache`](../crates/fg-index/src/worktree_cache.rs)（`TXWC` v2）提供 `CacheTreeNode`（`TREE` 跳过 `HEAD` 干净子树）与 `UntrackedCache`（`UNTR` 校验目录 mtime + `.gitignore` 摘要跳过未变更目录）；
  3. **Tier 2（零额外 `stat` 枚举 + 工作窃取池 + 4 桶规则索引）**：Windows 端采用 [`FindFirstFileExW`](../crates/fg-index/src/fs_enum_win.rs)（`FindExInfoBasic`）一次系统调用同时获取文件名与元数据，配合 [`run_dir_work_queue`](../src/bin/taxis_cmd/status_walk_pool.rs) 多深度动态工作窃取目录池以及 [`CompiledIgnoreBucketIndex`](../crates/fg-index/src/ignore_compiled.rs)（`exact_basenames` / `exact_rel_paths` / `pure_suffixes` / `wildcard_rules` 四桶索引，保留最后匹配优先语义）；
  4. **Tier 3（并行 `NeedsHash` 64 KiB 流式 SHA-1）**：对疑似 racy/变更候选用 [`StreamCrlfMode`](../crates/fg-core/src/models/streaming_hash.rs)（`Raw` / `ForceCrlfToLf` / `AutoCrlfToLf`）固定 64 KiB 栈缓冲执行 $O(1)$ 内存流式 SHA-1 校验，并对非竞争干净条目机会式刷新 `INDX` stat 缓存。
- **结构化治理与可观测子命令**：[`policy`](../src/bin/taxis_cmd/policy/mod.rs) 提供二进制 TXPF v4 的 `ext`、`hygiene`、`hook`、`log-gc`、`limits` 全套子命令；[`operation`](../src/bin/taxis_cmd/operation.rs) 与 [`diagnostics`](../src/bin/taxis_cmd/diagnostics_tool.rs) 提供面向 Agent 的 JJ 风格单行紧凑操作时间线（`--anomalies`、`--compact`、`--limit`、`--json`）与 7d/14d 分层磁盘 GC（详细实战配方参见 [`18-developer-and-agent-operations-handbook.md`](18-developer-and-agent-operations-handbook.md)）。
- **高级差分渲染、`ls-files` 零拷贝快路径与 SIMD 微基准**：
  - `taxis diff`（[`diff.rs`](../src/bin/taxis_cmd/diff.rs)、[`diff_advanced_render.rs`](../src/bin/taxis_cmd/diff_advanced_render.rs)）接入 `fg_algorithms::diff::AdvancedDiffEngine`，新增 `--detect-moves`（输出 `~ MOVE L..-L.. -> L..-L.. (sim=..%, .. inline edits)` 块及 `@L..:` 行内变更）、`--word-diff`（行内词元 `[-...-]{+...+}` 差异）与 `--format agent-compact`（等价 `--format=agent-compact`，输出紧凑头部 `=== <path> (+N/-M, moves=K) ===` 并折叠完整移动块）；
  - `taxis ls-files`（[`list_files.rs`](../src/bin/taxis_cmd/list_files.rs) `try_stream_flat_indx`）在纯缓存文本模式下对主仓库 `.taxis/repo.txc` `INDX` 节及原生链接工作树 `index.txi` 走 [`FlatIndxView`](../crates/fg-native/src/sections/indx_flat.rs) 零 `String` 堆分配流式输出（支持 `-s`/`--stage`、位置路径过滤与 `-z`；旧 `.git` 仓或 `--json`/其他状态标志回退常规路径）；
  - `taxis bench --simd`（[`bench_simd.rs`](../src/bin/taxis_cmd/bench_simd.rs)）探测并汇报 `CpuCaps`（结构体与 JSON 字段 `sse2`/`ssse3`/`sse42`/`pclmulqdq`/`avx2`/`neon`，表格头显示 `sse4.2`），运行 `crc32c_64k_simd`、`text_stats_64k_simd`、`common_prefix_64k_simd`、`diff_10k_lines_single_edit`、`diff_256_lines_bit_parallel_wide`、`diff_moved_150_lines_agent_compact`、`secrets_scan_clean_1mb_teddy` 与 `flat_indx_5k_zero_copy` 共 8 项微基准（支持 `--json`）。

### 1.1 已永久退役并闭环拒绝的 14 项历史命令
以下历史兼容通道与旧瓷器/空桩命令已从内核移除，调用一律返回非零退出码（由 `test_native_purification_invariants.rs` 回归守护）：
- 违禁转换/兼容通道：`git-export`、`git-import`、`init --git-compat`
- 旧邮件/注记/环境瓷器：`am`、`format-patch`、`notes`、`replace`、`var`、`check-attr`、`stripspace`
- 空桩与废弃迁移：`rerere`、`sparse-checkout`、`branch migrate`、`maintenance start|stop|register|unregister`

> **禁止静默兜底**：未实现或已退役命令严禁静默转发给系统 `git`，必须明确返回错误与可用命令列表。

---

## 2. 编译特性开关与两档发行配置（`Cargo.toml`）

### 2.1 Cargo Feature 矩阵与双轨发行版本
- **默认研发全特性（`default`）**：`["ast-gate", "mimalloc", "network", "archive"]`（微基准与 E2E 夹具引擎 `bench` 现为按需开启 `--features bench`，不纳入默认特性）。
- **发行版一 · 含 AST 全特性（`dist-ast`）**：`--no-default-features --features dist-ast`（启用 `["ast-gate", "mimalloc", "network", "archive"]`），保留完整 JS/TS（`oxc_parser`）与 Rust（`syn`，已裁剪 `quote`/`printing`/`proc-macro`）纯内存 AST 门禁与全部运行特性。
- **发行版二 · 无 AST 全特性（`dist-slim`）**：`--no-default-features --features dist-slim`（启用 `["mimalloc", "network", "archive"]`），仅剔除 `ast-gate` 解析器与 `bench`，**完整保留 `mimalloc`、`network`、`archive`/`unarchive`、守护进程 IPC、TAXC v2 容器及所有版本控制功能**（`diff --format ast-summary` 对 `.rs`/`.ts` 自动优雅降级为 `line-fallback` 行/ELOC 统计）。
- **纯本地极限裁剪（`--no-default-features`）**：移除全部可选特性，仅保留核心本地版本控制与 Git 数据协议读写能力。
- **`fg-algorithms` 可选 `wasm` 特性（`crates/fg-algorithms/Cargo.toml`）**：独立按需开启 `wasm = []`（`cargo check -p fg-algorithms --features wasm`），在 [`crates/fg-algorithms/src/diff/wasm_api.rs`](../crates/fg-algorithms/src/diff/wasm_api.rs) 暴露零额外依赖的 `diff_packed_offsets`（线性内存紧凑 `[old_start, old_end, new_start, new_end]` `Vec<u32>`）与 `diff_to_json`；该特性不纳入工作区默认特性与发行配置，对原生 `taxis-ast` / `taxis-slim` 二进制体积影响为 **0 字节**。

### 2.2 双轨编译优化配置与一键产物打包
- **`release`（默认速度优先）**：内核、存储、加密、压缩、差分与根 CLI 热路径保持 `opt-level = 3` + Fat LTO + `codegen-units = 1` + `strip = "symbols"`；冷治理/IPC/JSON/AST 子 crate（含 `oxc_*`、`syn`、`fg-gate`、`fg-transport`、`fg-topology`）使用 `opt-level = "s"` 控制体积。
- **`release-compact`（正式发行打包配置）**：根 CLI 切换至 `opt-level = "z"` + `panic = "abort"`（剥离 unwind 展开表），同时对 `fg-core`/`fg-object`/`fg-index`/`fg-algorithms`/`fg-pools`/`fg-native`/`fg-storage`/`zlib-rs`/`flate2`/`mimalloc` 等热路径保留 `opt-level = 3`。
- 一键输出双发行产物至 `target/dist/`（Windows `release-compact` 实测 `taxis-ast.exe` `6.92 MiB` / `7,251,968` 字节、`taxis-slim.exe` `6.06 MiB` / `6,349,824` 字节）：`pwsh -File scripts/ps1/build-dist.ps1 -Variant all` / `bash scripts/sh/build-dist.sh`。

---

## 3. 版本能力矩阵（`Edition`）与网络传输边界

定义于 [`crates/fg-core/src/constants/edition.rs`](../crates/fg-core/src/constants/edition.rs)，当前二进制常量 **`Edition::CURRENT = Edition::Engineering`**（能力与存储布局 `LayoutMode` 严格解耦）：

| 能力开关 | `Edition::Engineering`（当前构建） | `Edition::General`（规划） |
| :--- | :---: | :---: |
| `local_git_parity` | **`true`** | `true` |
| `network_transport`（`https://` / `ssh://` / `git://`） | **`false`（显式拒绝）** | `true` |
| `multi_repo_coordination` | **`false`** | `true` |

> **关键说明**：即使默认启用了 Cargo `network` 特性使 `clone`/`remote`/`fetch`/`push`/`pull` 子命令存在，当前 `Engineering` 构建下仍**故意禁用实时网络协议传输**（对 `https://`/`ssh://`/`git://` 显式报错并提示离线替代路径），而**本地文件系统路径远端与 Git Bundle v2（`taxis clone <bundle>` / `taxis bundle` / 本地 `push`/`fetch`）完全可用**。`MockTransport` 测试桩与 CLI 内存回环假推送/假拉取分支均已删除。

---

## 4. 常驻守护进程（`taxis daemon`）与本地帧 IPC 协议

### 4.1 运行模式（`src/bin/taxis_cmd/daemon.rs`）
- 无参数探测（`taxis daemon` / `taxis serve`）：执行内存态 IPC 编解码与 PacketLine 往返自检，并预热 `DaemonHotSession`；
- 单次请求：`--request <json>` 或 `--once`（经标准输入/输出执行单帧处理）；
- 常驻模式：`taxis daemon start` / `--persistent` / `--async-audit`（支持本地回环 TCP 或 UDS 会话鉴权与内置异步审计调度），通过 `taxis daemon stop` 停止。

### 4.2 线协议帧格式与 14 类消息（`crates/fg-transport/src/ipc.rs`）
- **帧头与上限**：4 字节大端序载荷长度前缀（`IPC_FRAME_HEADER_LEN = 4`）+ UTF-8 JSON 载荷；单帧载荷硬上限 `MAX_IPC_FRAME_PAYLOAD_BYTES = 16 MiB`（总帧长上限 `16 MiB + 4` 字节），超限或畸形帧闭环拒绝。
- **已定义 `IpcMessage` 变体（共 14 个）**：
  1. 会话认证：`HelloAuth { token }`（校验常驻会话运行时 nonce）；
  2. 核心仓库操作：`Ping { timestamp_ms }`、`Status { scope_prefix }`、`Stage { entries }`、`Commit { target_ref, parent_oids, entries, message, author_name, author_email, timestamp_sec, tz_offset }`、`DiffSlice { scope_prefix, base_oid, head_oid }`；
  3. 统一回执：`DaemonReceipt { receipt: IpcDaemonReceipt }`（携带微秒耗时 `latency_us`、内存热快照代次 `cache_generation`、`cache_hit`、`tree_oid`/`commit_oid`）；
  4. 异步审计调度：`ScheduleAudit { target_ref, force }`、`QueryAuditStatus`、`AuditStatus { active, paused, queued_jobs, last_review_id, last_tree_oid, last_audit_commit_oid, last_composite_score, last_decision, writes_audit_logs_dir }`、`QueryAuditReport { target_ref }`、`AuditReportResponse { found, audit_ref, commit_oid, evidence_json, receipt_json, aas_json }`；
  5. OS 原生 FSMonitor 增量脏路径协议：`QueryFsMonitorDirty { monitor_instance_id, since_epoch }`、`FsMonitorDirtyReply { active, monitor_instance_id, current_epoch, full_rescan_required, dirty_paths, dirty_dirs }`。
- **50 ms Cookie 同步屏障与 `DaemonFsMonitor` 集成**：
  - [`DaemonFsMonitor`](../src/bin/taxis_cmd/daemon_fsmonitor.rs) 在守护进程启动时挂接平台原生监听（Windows 端由 [`daemon_fsmonitor_win.rs`](../src/bin/taxis_cmd/daemon_fsmonitor_win.rs) 通过零依赖 `kernel32` `ReadDirectoryChangesW` 重叠 I/O 驱动），维护 `MAX_DIRTY_RECORDS = 16_384` 有界代次事件日志并过滤 `.taxis`/`.git`/`.worktrees` 内部子树；
  - 处理 `QueryFsMonitorDirty` 时，[`daemon_fsmonitor_cookie.rs`](../src/bin/taxis_cmd/daemon_fsmonitor_cookie.rs) 通过临时同步 Cookie 文件（`.fsmon-cookie-*` / `.taxis-fsmon-cookie-*`）与 `Condvar` 等待 **50 ms Cookie 同步屏障**（`COOKIE_BARRIER_TIMEOUT_MS = 50`），确保查询时刻之前的所有磁盘变更已落入事件日志；若队列溢出、`monitor_instance_id` 失配、Cookie 超时或平台监控未激活，则统一返回 `full_rescan_required = true` 由客户端 `status_collect` 闭环回退全量扫描。
- **热缓存、路由器复用与条件变量关停**：
  - [`DaemonHotSession`](../src/bin/taxis_cmd/daemon_runtime.rs) 以单一 `RwLock<DaemonHotCore>` 持有 `IndxSection`、`InMemoryIndexTree`、`DaemonHotCaches`（16 分片 `ShardedSieveCache`）、`DaemonFsMonitor` 与可复用 `Arc<OdbRouter>`（仅在 `pack` 目录签名变更时重建）；`Ping` / `Status` / `DiffSlice` / `QueryFsMonitorDirty` 走共享读锁，异步审计快照通过 `snapshot_for_audit` 复接同一 `OdbRouter`。
  - [`daemon_persistent.rs`](../src/bin/taxis_cmd/daemon_persistent.rs) 使用 `Condvar` 驱动的 `ShutdownSignal` 立即唤醒停机流程，消除固定休眠轮询。
  - **门禁受控 `exec_commit`**：写路径提交在物化对象与单锁 `RepoDocument::mutate_sections_atomic` 事务推进前强制执行 `enforce_commit_guards_for`——覆盖 `validate_repo_relative_path`、`BranchGovernanceFloor` / `PolicyFloor` 保险箱健康校验（按 `strict_vault = branch_floor.tier == BranchEnforcementTier::Strict` 对齐严格级别）、`BranchGuard::check_ref_mutation`、`CommitMessageGuard::parse_and_verify`、`DiskBlackboardStore::check_paths_or_full` 黑板租约校验，以及受 `HygieneProfile` 与双轨 `FileTaxonomyPolicy` 调制的行内载荷卫生与 `DiffBoundsGovernor` 门控。

---

## 5. 黑板路径租约存储（`DiskBlackboardStore`）

实现于 [`crates/fg-topology/src/blackboard.rs`](../crates/fg-topology/src/blackboard.rs)，通过 `taxis blackboard` (`bb`) 与 `taxis worktree add` 联动：
- **落盘位置**：`.taxis/blackboard/<sanitized_card_id>.intent.json`；
- **并发控制**：每次读写事务均通过 `ContainerFileLock` 获取对应锁文件 `<card_id>.intent.json.lock` 后执行原子替换写入（非无锁），自动裁剪过期 TTL 租约；
- **冲突阻断**：`worktree add` 在创建工作树前调用 `DiskBlackboardStore::check_paths`，若目标范围已被其他活跃 Agent 租用则立即以 `VERIFY_FAIL` 拒绝并报告冲突租约与剩余 TTL。

---

## 6. Git 二进制数据协议兼容面总结

Taxis 与外部 Git 生态的交互严格限定在标准二进制数据协议层，不涉及任何目录布局兼容：
- **对象模型（`fg-object`）**：`blob`、`tree`（目录隐式尾 `/` 排序）、`commit`、`tag` 均经 `validate-git-parity.js --require-git --require-taxis` 57 项向量逐字节验证（Windows Git 2.51.2 / Linux Git 2.47.3）；
- **打包与索引（`fg-storage`）**：Packfile v2（含 OFS/REF Delta）、IDX v2、MIDX、`CGPH` Commit-Graph 与 Git Bundle v2；
- **线协议（`fg-transport`）**：Smart Protocol v2 `pkt-line` 4 字节 Hex 帧与 sideband 编解码。

---

## 7. TypeScript / Ring 1 原生桥接与原生 E2E 基准场景

- **TypeScript 原生容器探测与守护进程转发**：
  - [`ts/native-binding.ts`](../ts/native-binding.ts) 提供 `resolveRepositoryLocation`（识别 `taxis-native` `.taxis/repo.txc` 与 `git-legacy` `.git` / `gitdir:` 指针）、`readTaxcHeadAndRefs` / `resolveTaxcRefOid`（只读解码 TAXC v2 `HEAD` 与 `REFS` 节）、`probeTaxisDaemonBridge`、`forwardPersistentDaemonIpc`（`HelloAuth` + 4B 长度前缀帧 TCP/UDS 转发）及 `invokeTaxisDaemonRequest`（`taxis daemon --once` stdin 帧调用）；对 `taxis-native` 仓库提交若无可用守护进程桥接则闭环拒收。
  - [`PraxisGitClient`](../ts/client/praxis-client.ts) 暴露 `isNativeTaxisRepo()`、`probeDaemonReadiness()` 与 `forwardDaemonRequest()`，在 `resolveGitRefOid` 中优先经 `resolveTaxcRefOid` 解析原生引用。
- **Ring 1 (`auto-refactor` Praxis) 双向桥接**：
  - [`taxis-worktree-backend.ts`](../../auto-refactor/src/core/praxis/vfs/taxis-worktree-backend.ts) 将上层 `LayerVFS` 工作区安全投射到 Ring 0 `taxis worktree add/remove` 并转发 `taxis verify --exec`；
  - [`taxis-audit-bridge.ts`](../../auto-refactor/src/core/praxis/taxis-audit-bridge.ts) 将 Ring 1 评审问题与 10D 指标编码为 schema-v1 驼峰 `AnalysisEvidence` JSON 并调用 `taxis audit ingest`（[`ingest_cmd.rs`](../src/bin/taxis_cmd/audit_cmd/ingest_cmd.rs) + [`ingest_seal.rs`](../src/bin/taxis_cmd/audit_cmd/ingest_seal.rs)）完成 `tree_oid` 对等验证与 `HMAC-SM3` 审计树封印。
- **原生 E2E 基准场景（`taxis bench --e2e --native`）**：
  - [`src/bin/taxis_cmd/bench_e2e.rs`](../src/bin/taxis_cmd/bench_e2e.rs) 通过 `--native` / `--native-only` 运行 `run_native_e2e_scenarios`，实测三项原生场景：`taxc_wkfl_roundtrip_zero_write`（`WKFL` 往返与 `MutationOutcome::Unchanged` 零写入验证）、`cli_hotpath_repoview_status_targeted`（`RepoView` + `collect_status_with_untracked` + 定向 `IgnoreMatcher`/`AttributeSet`）与 `daemon_ipc_codec_stage_status_commit`（`IpcCodec` 与 `DaemonHotSession` 阶段/状态/提交往返）。
