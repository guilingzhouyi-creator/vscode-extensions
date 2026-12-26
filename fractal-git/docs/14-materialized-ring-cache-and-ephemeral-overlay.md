# 14. 三级物化环形缓存、零落盘叠加层与临时检查点架构规范

> **所属模块**：`fractal-git/docs/`
> **核心代码**：[`crates/fg-storage/src/materialized_cache/`](../crates/fg-storage/src/materialized_cache/mod.rs)、[`crates/fg-storage/src/warm_slot_ring/`](../crates/fg-storage/src/warm_slot_ring/mod.rs)、[`crates/fg-storage/src/ephemeral_overlay/`](../crates/fg-storage/src/ephemeral_overlay/mod.rs)、[`crates/fg-storage/src/env_seed/`](../crates/fg-storage/src/env_seed/mod.rs)、[`crates/fg-algorithms/src/merge/last_write_wins.rs`](../crates/fg-algorithms/src/merge/last_write_wins.rs)、[`crates/fg-core/src/traits/call_contract.rs`](../crates/fg-core/src/traits/call_contract.rs)
> **CLI 入口**：`taxis vfs`、`taxis checkpoint` (`ckpt`)、`taxis seed`、`taxis worktree {add|remove --recycle|reslice}`、`taxis schema --calls`、`taxis bench --cache`

---

## 1. 设计动机与三级环+双辅助层全景

多 Agent 并发开发在传统工作树模型下面临四类典型开销：重复 `LooseOdb`/Pack 膨胀解压、跨切片切换工作区时的全量删建、高频微调试验写盘抖动、以及 `node_modules`/`target`/`.venv` 在每个工作树中重复拷贝。Taxis 在既有 native `.taxis/repo.txc` 容器、Path Jail 与 Ring 0 门禁之上，引入 **L1/L2/L3 三级环形缓存** 与 **`EphemeralOverlay` / `EphemeralCheckpoint` / `EnvSeedLayer`** 正交支撑层：

| 层级 | 组件与索引格式 | 淘汰策略 / 安全机制 | 解决的核心瓶颈 |
| :--- | :--- | :--- | :--- |
| **L1 跨进程物理 CAS 池** | `MaterializedBlobPool`<br>`cache/blobs/ring-index.txm` (`TXMC` CRC32C) | SIEVE 扫描抗性淘汰；硬链接/reflink 只读投影 + `Detach-on-Write`；`ContainerFileLock` | 多工作树共享不可变 blob，消除重复 ODB 解压与同卷拷贝 |
| **L2 温工作树槽位环** | `WarmSlotRing` + `reslice_slot_incremental`<br>`cache/warm-slots/slots.txm` (`TXWS` CRC32C) | `sanitize_slot_directory` 清除未跟踪敏感文件与脏修改后进环复用 | 高重叠率工作树切换改为差异补丁与权限翻转（只读 $\leftrightarrow$ 可写） |
| **L3 守护进程热缓存环** | `DaemonHotCaches`（`src/bin/taxis_cmd/daemon_hot_cache.rs`） | 提交 / 树 / 对象 / 叠加层 SIEVE 热环 | 常驻 `taxis daemon` 迭代循环零锁命中提交图与热点叠加层 |
| **零落盘虚拟叠加层** | `OverlayStore` + `EphemeralOverlay`<br>`cache/overlays/<session>.txo` (`TXOV` CRC32C) | `normalize_overlay_rel_path` 拦截 `..`/`.taxis`/`.git`；写入不落盘直至 `flush` | 支持 Agent 毫秒级读写改删查，再一次性 `Detach-on-Write` 落盘 |
| **MCTS 临时试验检查点** | `refs/fractal/ephemeral/<cell>/<card>/<agent>/<id>` | `fg-topology` 与 `fg-gate` 无条件阻断 `merge`/`rebase`/`push` | 无门槛保存/分叉/回滚，晋级受控分支时须过全套 Ring 0 门禁 |
| **正交依赖种子层** | `EnvSeedStore` + `seeds.txm` (`TXES` CRC32C) | SM3 lockfile 哈希寻址 + Windows Junction / Unix Symlink + 跟踪路径冲突拒绝 | 跨工作树零拷贝挂载外部依赖目录，删除工作树不伤共享载荷 |

---

## 2. L1/L2/L3 环形缓存与增量重切片协议

### 2.1 L1 跨进程物理 CAS 池（`MaterializedBlobPool`）
- **布局与一致性**：位于 `<common_dir>/cache/blobs/<ab>/<oid>`，索引文件 `ring-index.txm` 采用 **`TXMC` v1 + CRC32C** 校验和与原子替换写入；索引损坏或超预算时自动退化重建，不阻断主工作流程。
- **同卷零拷贝与写时分离**：与目标工作树位于同一文件系统卷时，`ReadOnlyGhost`（范围外只读文件）优先使用硬链接/reflink 映射，可写范围内文件按 `Detach-on-Write` 分离为独立只写副本；绝不通过共享硬链接反向污染缓存池。
- **SIEVE 扫描抗性**：采用单访问位（`visited`）SIEVE 指针替代纯 FIFO/LRU，顺序扫描大量一次性对象不会驱逐正在被多 Agent 重复命中的热点文件（实测工作负载中热点命中保持在完整集合而纯 FIFO 归零）。

### 2.2 L2 温工作树槽位环与 Zero-Leakage Sanitizer（`WarmSlotRing`）
- **回收清洗**：`taxis worktree remove --recycle <path>` 在 `WorktreeReclaimer` 确认工作区可安全回收后，调用 `sanitize_slot_directory` 移除 `.taxis` 元数据文件、所有符号链接/Reparse 点、以及任何未跟踪/含秘密信息的脏文件，将纯净工作树移入 `.taxis/cache/warm-slots/` 并在 `slots.txm`（`TXWS` CRC32C）登记基础提交与作用域清单。
- **差异重切片（`taxis worktree reslice` 与 `worktree add` 温命中）**：选取重叠度最高的槽位后调用 `reslice_slot_incremental`：对相同 `(oid, mode)` 且作用域一致的文件 `noop` 跳过；由只读转可写执行 `detach_for_write` 并对共享 CAS 源重新断言只读；由可写转只读恢复硬链接；仅增删变更文件，并同步更新目标 `StagingIndex` 与 `WKTR` 记录。传入 `--no-warm-slot` 可显式绕过复用。

### 2.3 L3 守护进程热缓存（`DaemonHotCaches`）
- 在 `DaemonHotSession` 内维护 `commits`、`trees`、`blobs` 与 `overlays` 四个定额 SIEVE 环形表（叠加层默认预算 `DEFAULT_DAEMON_OVERLAY_CACHE_BYTES`），配合 `put_overlay` / `get_overlay` / `invalidate_overlay` 与条件变量关停信号支撑多轮代理循环。

---

## 3. `EphemeralOverlay` (`taxis vfs`) 与 MCTS 临时检查点 (`taxis checkpoint`)

### 3.1 零落盘叠加层（`taxis vfs`）
- **双路径读与作用域隔离**：`taxis vfs <read|list|stat|grep|write|edit|rm|diff|flush|clear|sessions>` 以指定基准提交树为不可变只读底座，在内存/`.txo` 叠加层（`TXOV` CRC32C）记录新增、修改与 `OverlayEntry::Delete` 删除墓碑。`check_writable_scope` 与 `normalize_overlay_rel_path` 强制阻断目录穿越、越权写入活性作用域之外路径以及触碰 `.taxis/` 或 `.git/`。
- **受控落盘**：`taxis vfs flush [--session <id>] [--worktree <path>] [--clear]` 执行 `flush_overlay_to_worktree`，自动触发硬链接 `detach_for_write` 并清理墓碑目标；落盘前工作区保持零物理修改。

### 3.2 临时 MCTS 检查点与 Ring 0 `promote` 漏斗
- **隔离命名空间**：`taxis checkpoint save|list|fork|rewind|diff|promote` 将试验树与提交锚定在 `refs/fractal/ephemeral/<cell>/<card>/<agent>/<id>`。`save` 支持 `--from-vfs <session>` 直接把虚拟叠加层打包为原生 Git Tree/Commit 对象。
- **脏工作树精准回滚**：`checkpoint rewind` 通过 `apply_tree_to_worktree` 与 `observed_disk_oid` 比对工作区 `worktree_stat` 及真实磁盘字节 OID，即使外部直接改写了已匹配 `StagingIndex` 的文件也能准确覆盖恢复。
- **不可绕过晋级门禁**：`fg-topology::verifier` 与 `fg-gate::{pre_receive, branch_guard}` 无条件拒绝 `EphemeralCheckpoint` 直接参与 `merge`、`rebase`、`push` 与远端推送。仅 `taxis checkpoint promote <id> -m <msg>` 可向受控目标引用发起晋级，且晋级前必经 `BranchGuard`、`CommitMessageGuard::parse_and_verify_with_symbols`、`enforce_diff_bounds` 与 `enforce_snapshot_audit`（含 conflict marker / 密钥 / AST 审查）。

---

## 4. `EnvSeedLayer`、策略门控 `.taxis-lww` 与 CLI 契约桩

### 4.1 正交依赖种子层（`EnvSeedStore` + `taxis seed`）
- **存储与挂载**：`taxis seed create --kind <node|cargo|python|...> --lockfile <path> --from <dir> [--mount-path <rel>]` 以锁文件 SM3 摘要派生 `<kind>-<hash16>` 标识并存入 `.taxis/cache/env-seeds/`（`TXES` CRC32C 索引）；`taxis worktree add ... --seed-mount <seed-id[:rel]>` 或 `taxis seed mount` 在 Windows 上通过 `fg_native::create_junction`（自动规范化 `\` 与回滚清理）挂载 NTFS Junction，在 Unix 上创建符号链接（或 `--writable` 显式拷贝）。
- **防污染与安全卸载**：`assert_no_tracked_collision` 拒绝与 Git 跟踪路径同名或存在父子嵌套关系的挂载点；`remove_slot_tree_safe` / `worktree remove` 卸载工作树时仅解除 reparse/symlink 指向，绝不递归删除共享种子载荷目录。

### 4.2 策略门控 `.taxis-lww`（`fg-algorithms::merge::last_write_wins`）
- 仅在同时满足**仓库显式开启 `merge.allowlww = true`**、**路径匹配 `.taxis-lww` 规则**、且 **`FileArtifactKind != FileArtifactKind::SourceCode`** 时，三路合并才按双方提交时间戳执行最新写入胜出；所有源码文件一律闭环保持冲突待审。

### 4.3 Phase 4 CLI-Only 调用契约桩与基准/运维命令
- **契约与拒绝码**：[`fg_core::traits::call_contract`](../crates/fg-core/src/traits/call_contract.rs) 定义 `ActionRefusalCode`（9 项 `snake_case` 规范拒绝码，含 `EphemeralMergeBlocked`、`LwwSourceCodeBlocked`、`SeedTrackedCollision`、`OverlayScopeEscape`、`SurfaceNotWired` 等）、`CallContractSpec` 与 `CallSurfaceAdapter` 抽象接口。
- **CLI 自省与运维**：`taxis schema --calls [--group <name>] [--json]` 映射 `COMMAND_TABLE` 与拒绝码清单（当前发布面专注命令行 CLI 与 Rust 内核完备性，非 CLI 传输绑定保持 `SurfaceNotWired`）；`taxis bench --cache [--json]` 评测 SIEVE 抗扫描、L1 命中、L2 20-diff 重切片及 VFS 100 步叠加；`taxis doctor` 校验 `materialized cache`/`warm slot ring`/`ephemeral overlays`/`env seed store` 四类状态，`taxis gc --prune-cache` 统一回收孤立缓存与过期槽位/种子。

---

## 5. 与 `Ephemeral-AI-Lab/layerfs` 的关系总结

Taxis 借鉴了 LayerFS 将「不可变历史底座 + 轻量化叠加层 + 廉价 MCTS 检查点 + 依赖环境复用层」引入 Agent 工作流的架构思路，并在存储格式、内核安全与拓扑并发模型上完全以纯 Rust 重建与增强：Taxis 将元数据收敛至单一 `repo.txc` 容器并隔离 `.git/`、在 `Overlay`/`Seed`/`Checkpoint` 全路径强制 Path Jail 与 `SourceCode` 禁 LWW 护栏，且将 L1/L2/L3 环形 SIEVE 缓存直接融合进原生工作树投影与守护进程热路径之中。
