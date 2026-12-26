# 02. Git 现代生态调查与设计借鉴说明

> **所属模块**：`fractal-git/docs/`
> **核心议题**：客观说明 Taxis (`fractal-git`) 对 `gitoxide`、`Jujutsu (jj)`、`plasma-ai/fractal`、`hatchzip` 与 `Ephemeral-AI-Lab/layerfs` 的设计借鉴与实现差异，澄清哪些属于架构参考、哪些属于独立实现。

---

## 1. 与 `gitoxide` (`gix`) 的关系澄清：仅借鉴分层设计，无依赖关系

> **事实澄清**：`fractal-git` 的 `Cargo.toml` 中**不包含任何 `gix-*` 依赖**。早期规划文档曾讨论引入 `gix-object` / `gix-odb`，但最终落地采用的是**完全独立的 10-crate 纯 Rust 自研实现**（依赖基础原语 `sha1`、`sha2`、`flate2`/`zlib-rs`、`parking_lot` 等）。

我们从 `gitoxide` 借鉴的核心工程经验是**分层解耦思想**：
- 将底层对象编解码（`fg-object`）、纯算法（`fg-algorithms`）、缓冲池（`fg-pools`）、存储引擎（`fg-storage`）与上层拓扑/传输/门禁拆分为单向无环（DAG）子系统；
- 剥离传统 Git 单文件 `.git/index` DIRC 耦合：目前 Taxis 已移除 `fg-index` 中的 DIRC 编解码器，暂存区统一以原生 TAXC v2 `INDX` 节存储在 `.taxis/repo.txc` 中，并保留纯内存 `InMemoryIndexTree` 供无文件锁树组装使用。

---

## 2. 对 Jujutsu (`jj`) 的分析与差异取舍

`jj`（Jujutsu）在现代版本控制领域验证了多项有价值的理念，包括工作副本快照化、将冲突结构化表示（First-Class Conflicts）以及操作日志（Operation Log）。

### 2.1 在多 Agent 协作场景中需权衡的工程问题
1. **隐式自动吸纳 vs. 显式步次提交**：自动将工作区改动吸纳进当前变更对人类交互友好，但多步骤 Agent 探索（实现 → 测试 → 清理）通常需要显式的提交边界与可追溯的门禁检验点；
2. **单工作区串行写 vs. 多工作树/范围隔离**：并发运行的多个 SubAgent 需要独立的路径范围（Path Jail / 黑板租约）与独立分支/工作树；
3. **与 `.git/` 混部（Colocated）的状态同步复杂度**：在同一目录同时维护 `.git/` 与私有状态容易带来索引与引用同步边界问题。

### 2.2 Taxis 的架构取舍
- **原生 `.taxis/` 独立布局**：Taxis 放弃 `.git/` 混部与仓库互转（`git-export`/`git-import` 已移除），本地状态统一收敛于 `.taxis/repo.txc`（TAXC v2 容器，含 `OPLG` 操作日志节与 `CONF`/`HEAD`/`REFS`/`INDX`/`PROM`/`WKTR`）+ `.taxis/objects/`；
- **仅在数据协议层与 Git 互通**：通过标准 Git Bundle v2、Packfile v2 与 Smart Protocol v2 (`fetch`/`push`) 与外部 Git 仓库交换对象，消除本地目录双写漂移；
- **显式提交门禁**：保留显式 `taxis add` / `taxis commit` 及分支拓扑守卫，避免跨步骤隐式合并。

---

## 3. 与 `plasma-ai/fractal` 的设计对比

`plasma-ai/fractal` 提出了用递归工作树组织多 Agent 任务的思路。二者在实现形态上的客观差异如下：

| 维度 | `plasma-ai/fractal` | `fractal-git` (Taxis 当前实现) |
| :--- | :--- | :--- |
| **实现语言与形态** | Python 脚本封装外部 `git` CLI | 独立 10-crate 纯 Rust 单二进制（`taxis`）+ TypeScript 编排与 schema 校验模块 |
| **工作树机制** | 调用系统 `git worktree add` 执行完整物理检出 | 支持 `taxis worktree add <rel> --mode <virtual\|cow\|sparse> --scope <prefix>`，元数据登记于 `repo.txc` `WKTR` 节，结合 Path Jail 与黑板路径租约防冲突 |
| **索引与并发锁模型** | 依赖系统 `.git/index` 与 `.git/index.lock` | 内存态 `InMemoryIndexTree` 支持无锁树组装；对象写入 `.taxis/objects/` 为内容寻址原子重命名；多进程更新 `.taxis/repo.txc` 经 `ContainerFileLock`（`.taxis/repo.txc.lock`）串行原子提交 |
| **质量与安全把关** | 依赖外部检查或模型自检 | 内置提交信息契约、五层分支文法守卫、TKCV 静态词法/结构检查、可选 `audit_engine` 多语言 AST 检查、IKCE 静态变异候选与外部执行器契约、v1 SM3/HMAC-SM3 回执校验与 `.taxis/quarantine/` 隔离 |

---

## 4. 对 HatchZip (`xevrion/hatchzip`) 的借鉴与 TIPSE 实现

`xevrion/hatchzip` 验证了在磁盘空间受限时通过逆向提取与文件尾部截断（或稀疏打洞）降低解压峰值空间的思路，使峰值磁盘占用从 $S_{\text{archive}} + S_{\text{extracted}}$ 降至约 $\max(S_{\text{archive}}, S_{\text{extracted}}) + \Delta_{\text{batch}}$。

Taxis 在 `fg-algorithms::space_plan` 与 `fg-storage::in_place`（TIPSE）中实现了对应内核子系统：
- **事前水位仿真（`SpacePlan`）**：基于 `i128` 宽整型模拟最低可用空间波谷，默认保留 100 MiB 安全余量，不足时在落盘前返回 `FractalError::InsufficientDiskSpace`；
- **崩溃日志与可逆恢复**：`InPlaceJournal` 在每次尾部截断前记录并 `fsync` 已提取成员；中止时 `ArchiveRestorer` 可重建剩余 ZIP 的 Central Directory 与 EOCD；
- **ODB 集成**：`taxis unarchive --to-odb` 支持直接写入 `.taxis/objects/`，`taxis bundle unbundle --in-place` 支持在尾部校验与 `repo.txc` 引用更新完成后截断源 Bundle，`taxis repack --low-disk` 支持按分片上限（默认 64 MiB）递进打包并清理已入包松散对象。

---

## 5. 对 `Ephemeral-AI-Lab/layerfs` 的借鉴与能力互补

`Ephemeral-AI-Lab/layerfs` 验证了面向 Agent 原生工作流的四项核心理念：不可变只读基座之上挂载轻量可写叠加层、支持低成本分支试错与回滚的试验检查点、正交外部依赖挂载以及非源码状态文件的冲突放行。

| 对比维度 | `Ephemeral-AI-Lab/layerfs` 设计思路 | `fractal-git` (Taxis) 原生纯 Rust 落地 |
| :--- | :--- | :--- |
| **底层仓库模型** | 依托外部传统 Git 目录与工具栈 | 原生 `.taxis/repo.txc` (TAXC v2) 单容器 + 五层分形工作树，仅在数据协议层互通 |
| **缓存与工作树投影** | 面向 Agent 虚拟视图与写时叠加 | 新增三级 SIEVE 环形缓存（L1 CAS 硬链接池 `TXMC` + L2 温槽位环 `TXWS` 与 NTFS Detach-on-Write + L3 守护进程热环） |
| **零落盘叠加与试验树** | 强调不污染物理磁盘的快速试验与回滚 | `EphemeralOverlay` (`TXOV`, `taxis vfs`) + `refs/fractal/ephemeral/*` (`taxis checkpoint`)，并新增拓扑与 `pre_receive` 硬阻断确保仅 `checkpoint promote` 可过 Ring 0 门禁 |
| **依赖层与冲突放行** | 支持共享环境挂载与自动化合入策略 | `EnvSeedLayer` (`TXES`, SM3 lockfile + 安全 Junction/Symlink 挂载并禁止与跟踪路径碰撞)；`.taxis-lww` 受 `merge.allowlww` 开关与 `FileArtifactKind::SourceCode` 永久禁 LWW 双重守卫 |

> 完整设计细节、CRC32C 索引格式与 CLI 契约自省规范请参阅专册 [`14-materialized-ring-cache-and-ephemeral-overlay.md`](14-materialized-ring-cache-and-ephemeral-overlay.md)。
