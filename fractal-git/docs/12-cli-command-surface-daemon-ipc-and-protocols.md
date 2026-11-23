# 12. Taxis CLI 命令面、常驻守护进程 IPC 与协议边界规约

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`src/bin/taxis_cmd/registry.rs`](../src/bin/taxis_cmd/registry.rs)、[`registry_{early,middle,late}.rs`](../src/bin/taxis_cmd/registry_early.rs)、[`crates/fg-transport/src/ipc.rs`](../crates/fg-transport/src/ipc.rs)、[`src/bin/taxis_cmd/daemon.rs`](../src/bin/taxis_cmd/daemon.rs)、[`crates/fg-topology/src/blackboard.rs`](../crates/fg-topology/src/blackboard.rs)、[`crates/fg-core/src/constants/edition.rs`](../crates/fg-core/src/constants/edition.rs)
> **领域治理规则**：`FGT-COR-001`、`FGT-TRN-001`、`FGT-OBJ-001`、`FGT-STO-001`

---

## 1. 活跃 CLI 子命令表（编译期静态组装，共 96 项）

`src/bin/taxis_cmd/registry.rs` 在编译期将 `registry_early`（32）、`registry_middle`（33）与 `registry_late`（31）拼接为 `&'static [CommandSpec]` 零堆分配分派表。`--help`、命令分派与未实现拒绝提示共用同一真源。

| 功能域 | 活跃子命令与别名（括号内为简写/别名） | 编译特性开关 |
| :--- | :--- | :--- |
| **仓库生命周期与布局** | `init`, `doctor`, `relocate`, `install`, `uninstall`, `policy`, `config` (`cfg`), `version` (`-v`/`--version`), `help` (`-h`/`--help`), `diagnostics` (`diag`) | 始终启用 |
| **工作区与暂存区（`INDX`）** | `status` (`st`), `add`, `rm`, `mv`, `restore`, `diff` (`di`), `ls-files`, `check-ignore`, `clean`, `stash`, `apply` | 始终启用 |
| **提交、分支与历史重写** | `commit` (`ci`), `branch` (`br`), `checkout` (`co`), `switch` (`sw`), `merge` (`mg`), `reset`, `rebase` (`rb`), `cherry-pick` (`cp`), `revert`, `tag` | 始终启用 |
| **历史查询与差异分析** | `log` (`lg`), `show` (`sh`), `rev-list`, `rev-parse`, `merge-base`, `reflog`, `grep`, `shortlog`, `describe`, `blame`, `bisect`, `range-diff`, `cherry`, `patch-id`, `name-rev` | 始终启用 |
| **Git 数据协议底层管道** | `hash-object`, `cat-file`, `ls-tree`, `mktree`, `write-tree`, `read-tree`, `commit-tree`, `update-index`, `mktag`, `verify-commit`, `verify-tag`, `merge-tree`, `show-ref`, `for-each-ref`, `update-ref`, `symbolic-ref`, `bundle`, `repack` (`pack-objects`), `unpack-objects`, `index-pack`, `multi-pack-index` (`midx`), `commit-graph`, `count-objects`, `gc`, `prune`, `fsck`, `maintenance` | 始终启用 |
| **分形工作树、租约与操作日志** | `worktree` (`wt`), `reclaim`, `blackboard` (`bb`), `project` (`pj`), `submodule` (`sub`), `operation` (`op`), `undo` | 始终启用 |
| **门禁、晋级与审计检疫** | `verify` (`gate`/`check`), `gate-slice` (`slice-gate`), `authority` (`auth`), `promotion` (`pm`/`promo`), `quality` (`trace`), `audit` (`aud`), `quarantine` (`quar`), `daemon` (`serve`) | 始终启用 |
| **远端同步与克隆** | `clone`, `remote`, `fetch`, `push`, `pull` | `feature = "network"`（默认开启） |
| **原位归档（TIPSE）** | `archive`, `unarchive` (`extract`) | `feature = "archive"`（默认开启） |
| **性能微基准** | `bench` (`benchmark`) | `feature = "bench"`（默认开启） |

### 1.1 已永久退役并闭环拒绝的 14 项历史命令
以下历史兼容通道与旧瓷器/空桩命令已从内核移除，调用一律返回非零退出码（由 `test_native_purification_invariants.rs` 回归守护）：
- 违禁转换/兼容通道：`git-export`、`git-import`、`init --git-compat`
- 旧邮件/注记/环境瓷器：`am`、`format-patch`、`notes`、`replace`、`var`、`check-attr`、`stripspace`
- 空桩与废弃迁移：`rerere`、`sparse-checkout`、`branch migrate`、`maintenance start|stop|register|unregister`

> **禁止静默兜底**：未实现或已退役命令严禁静默转发给系统 `git`，必须明确返回错误与可用命令列表。

---

## 2. 编译特性开关与两档发行配置（`Cargo.toml`）

### 2.1 Cargo Feature 矩阵
- **默认全特性（`default`）**：`["bench", "ast-gate", "mimalloc", "network", "archive"]`
- **纯本地极简裁剪（`--no-default-features`）**：移除 `bench`、`oxc_parser` AST 门禁、`mimalloc` 分配器、网络命令与归档编解码器，保留完整本地版本控制与 Git 数据协议读写能力。

### 2.2 双轨发行优化配置
- **`release`（速度优先默认）**：内核、存储、加密、压缩、差分与根 CLI 热路径保持 `opt-level = 3` + Fat LTO + `codegen-units = 1` + `strip = "symbols"`；冷治理/IPC/JSON/AST 子 crate（`fg-gate`/`fg-transport`/`fg-topology`/`serde*`/`chrono`/`oxc_*`）使用 `opt-level = "s"` 控制单态体积。
- **`release-compact`（极简体积分发）**：根 CLI 切换至 `opt-level = "s"` + `panic = "abort"`（剥离 `.eh_frame` 展开表），同时对 `fg-core`/`fg-object`/`fg-index`/`fg-algorithms`/`fg-pools`/`fg-native`/`fg-storage`/`zlib-rs`/`flate2` 保留 `opt-level = 3`。
- Linux x86_64 实测体积（Rust 1.99.0 + `mold`）：`release` 全特性 `8.2 MiB`、`release` 纯本地 `6.1 MiB`、`release-compact` 纯本地 `4.3 MiB`。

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

### 4.2 线协议帧格式与 12 类消息（`crates/fg-transport/src/ipc.rs`）
- **帧头与上限**：4 字节大端序载荷长度前缀（`IPC_FRAME_HEADER_LEN = 4`）+ UTF-8 JSON 载荷；单帧载荷硬上限 `MAX_IPC_FRAME_PAYLOAD_BYTES = 16 MiB`（总帧长上限 `16 MiB + 4` 字节），超限或畸形帧闭环拒绝。
- **已定义 `IpcMessage` 变体（共 12 个）**：
  1. 会话认证：`HelloAuth { token }`（校验常驻会话运行时 nonce）；
  2. 核心仓库操作：`Ping { timestamp_ms }`、`Status { scope_prefix }`、`Stage { entries }`、`Commit { target_ref, parent_oids, entries, message, author_name, author_email, ... }`、`DiffSlice { scope_prefix, base_oid, head_oid }`；
  3. 统一回执：`DaemonReceipt { receipt: IpcDaemonReceipt }`（携带微秒耗时 `latency_us`、内存热快照代次 `cache_generation`、`cache_hit`、`tree_oid`/`commit_oid`）；
  4. 异步审计调度：`ScheduleAudit { target_ref, force }`、`QueryAuditStatus`、`AuditStatus { active, paused, queued_jobs, last_review_id, last_tree_oid, last_audit_commit_oid, last_composite_score, last_decision, writes_audit_logs_dir }`、`QueryAuditReport { target_ref }`、`AuditReportResponse { found, audit_ref, commit_oid, evidence_json, receipt_json, aas_json }`。
- **热缓存一致性**：`DaemonHotSession` 直接追踪 `.taxis/repo.txc` 快照，已移除早期针对松散 `.taxis/index` 的 mtime 竞争协调逻辑。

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
