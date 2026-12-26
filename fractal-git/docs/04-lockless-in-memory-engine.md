# 04. 内存虚拟树索引、TAXC 容器锁与对象物化内核

> **所属模块**：`fractal-git/docs/`
> **核心议题**：准确说明 `InMemoryIndexTree` 内存树组装、`.taxis/objects/` 不可变内容寻址写入，以及多进程下 `.taxis/repo.txc` 经 `ContainerFileLock` 原子落盘的真实并发与持久化模型。

---

## 1. 概念澄清：哪里无锁，哪里有锁？

为避免“全局无锁（Lock-Free）”带来的误解，必须将 Taxis 的操作清晰拆分为三个物理层：

| 层次 | 存储介质 / 模块 | 并发与锁机制（客观事实） |
| :--- | :--- | :--- |
| **1. 内存树构建与树对象序列化** | `crates/fg-index/src/lockless_tree.rs` (`InMemoryIndexTree`) | **无文件锁、无共享**：每个调用方持有独立的 `BTreeMap` 内存索引，可在多线程或并发计算中独立组装嵌套目录树，不触发 `.git/index.lock` 争用。 |
| **2. 不可变对象持久化** | `.taxis/objects/` (`LooseOdb`) | **无集中锁**：对象按内容哈希寻址（与 Git SHA-1 逐字节等价），通过「临时文件写入 → 原子重命名」落盘；同内容对象幂等去重。 |
| **3. 仓库元数据与索引持久化** | 主工作树：`.taxis/repo.txc`<br>链接工作树：`.taxis/projections/<wt_id>/` | **共享主容器互斥 + 链接工作树分片隔离**：更新 `.taxis/repo.txc` 中的全局/主树节时通过 `ContainerFileLock`（`.taxis/repo.txc.lock`）互斥并执行单锁懒加载 `SectionTxn` 原子替换；链接工作树将各自私有的 `HEAD`、`index.txi` 与 `workflow.txw` 隔离落盘至 `projections/<wt_id>/`，避免与主干提交相互覆盖工作流状态。 |

> **历史清理与热路径零拷贝说明**：`fg-index` 中的旧 DIRC v2/v4 `.git/index` 二进制编解码器（`index_file.rs`、`index_tail.rs`）与 `virtual_inode.rs` 已删除；`fg-storage` 中的平行 `cas_backend.rs` / `cas_bridge.rs` 也已移除。CLI 读取热路径通过 `RepoView::index_cow` / `object_shared`、`IndxSection::into_entries`（所有权零克隆转移）、`GitTreeIter::remaining_len`、空规则 `O(1)` 快速短路的 `IgnoreMatcher`、统一公共目录解析 `resolve_common_dir` 以及单遍并行工作树扫描（`status_walk.rs` / `status_walk_subtree.rs`）降低内存复制与 NTFS 目录遍历成本。

---

## 2. 内存树组装（`InMemoryIndexTree`）与原生暂存区（`StagingIndex` / `INDX`）

### 2.1 `InMemoryIndexTree` 前缀栈组装（`crates/fg-index/src/lockless_tree.rs`）
Git 对 Tree 对象的二进制编码要求：
1. 条目格式：`<mode_octal> <filename>\0<20_bytes_binary_oid>`（目录 `40000`、普通文件 `100644`、可执行文件 `100755`、符号链接 `120000`、gitlink `160000`）；
2. **目录尾斜杠排序规则**：文件与子目录混排时，目录按附加 `/`（`0x2F`）的字节序参与比较（例如 `dir_b/` 排在 `dir_b.txt` 之后）。

源码实现的关键机制：
- **单出口路径归一化与零分配借用**：`normalize_path` / `normalize_lookup` 对已规范的 `/` 路径返回 `Cow::Borrowed`，避免无谓堆分配；稀疏折叠目录在查找键中去掉尾 `/`，展示与序列化时经 `sparse_display_path` 恢复尾 `/`；
- **前缀栈目录树合成**：使用 `DirectoryFrame` 前缀栈按有序键单遍扫过 `BTreeMap<String, StagingEntry>`，栈内存仅与**目录深度**成正比（$O(\text{depth})$），而非为全仓每个目录提前分配嵌套 `BTreeMap`；
- **四阶段冲突槽分离**：未合并冲突条目单独存放于 `conflicts: BTreeMap<String, ConflictStageSlot>`（Stage 1 Base / Stage 2 Ours / Stage 3 Theirs），与已解决条目严格隔离；
- 最终将缺失的 Blob / Tree 对象原子写入 `.taxis/objects/`，经 57 项系统 `git` 向量验证逐字节等价。

### 2.2 CLI 原生索引适配器（`native_index.rs` ↔ `INDX` / `index.txi`）
- CLI 索引命令通过 `StagingIndex::load` / `StagingIndex::save_atomic`（底层借用 `IndxSection::into_entries` 消除整表重建克隆）读写主仓库 `.taxis/repo.txc` 中的 `INDX` 节或链接工作树专属 `projections/<wt_id>/index.txi`（详见 [`11-taxc-native-container-and-repo-layout.md`](11-taxc-native-container-and-repo-layout.md)）；
- 每条 `INDX` 记录携带 56 字节 `StatCache`（`mtime`/`ctime` 纳秒精度、`size`、`dev`、`ino`、`uid`、`gid`）与三项标志位（`FLAG_ASSUME_VALID`、`FLAG_SKIP_WORKTREE`、`FLAG_INTENT_TO_ADD`）；当 `StatCache::is_observed()` 为 `false` 或启用 `core.autocrlf` 时不走长度快捷判定，避免漏检脏文件。
- `taxis status` 通过 `walk_worktree_unified`（`status_walk.rs`）+ `walk_top_unified`（`status_walk_subtree.rs`）在单遍并行遍历内联采集工作树 `DirEntry` 元数据并复用空规则 `IgnoreMatcher` $O(1)$ 快速路径，消除独立 `stat` 与未追踪目录遍历的双重磁盘扫描。

---

## 3. 提交物化与容器原子更新流程

```mermaid
sequenceDiagram
  autonumber
  participant Caller as CLI / 上层调用方
  participant Idx as InMemoryIndexTree / native_index
  participant ODB as .taxis/objects/ (LooseOdb)
  participant Lock as ContainerFileLock (repo.txc.lock)
  participant Ctx as .taxis/repo.txc (TAXC v2)

  Caller->>Idx: 读取或组装索引条目
  loop 变更文件
    Caller->>ODB: 写入 zlib 压缩 GitBlob (临时文件 + 原子 rename)
  end
  Idx->>ODB: 自底向上写入各层 GitTree 对象
  Caller->>ODB: 写入 GitCommit 对象，得到 commit_oid

  Caller->>Lock: 获取 .taxis/repo.txc.lock 独占锁
  Lock->>Ctx: 局部替换 HEAD / REFS / INDX 节并重算 CRC32C
  Lock->>Ctx: 写入同目录临时文件 -> 原子 rename 覆盖 repo.txc
  Lock-->>Caller: 释放锁并返回 commit_oid
```

---

## 4. 实测延迟参考（非承诺下限）

以下数据来自 Linux x86_64 `/tmp` 上 5,000 文件纯原生 `.taxis/` 仓库（`taxis` `release` 默认全特性构建）的实测端到端 CLI 耗时（包含进程启动与磁盘持久化）：
- `taxis add .`（5,000 文件冷写入 `.taxis/objects/` + 更新 `INDX`）：`157.31 ms`
- `taxis commit`（5,000 文件首次整树物化与 `repo.txc` 更新）：`107.53 ms`
- `taxis ls-files`（5,000 条 `INDX` 读取，5 次中位数）：`7.62 ms`
- `taxis commit`（单文件增量提交）：`36.45 ms`
- 底层内存树差分微基准（`canonical_tree_diff_streaming`，`taxis bench -m 5`）：Linux `739 ns` / Windows `814 ns`

实际耗时取决于文件系统类型（NTFS vs ext4/tmpfs）、文件数量、杀毒软件扫描与并发锁竞争程度。
