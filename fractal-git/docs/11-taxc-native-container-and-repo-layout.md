# 11. TAXC v2 原生二进制容器、节格式与 `.taxis/` 仓库布局规约

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`crates/fg-native/src/constants.rs`](../crates/fg-native/src/constants.rs)、[`crates/fg-native/src/container.rs`](../crates/fg-native/src/container.rs)、[`crates/fg-native/src/container_lock.rs`](../crates/fg-native/src/container_lock.rs)、[`crates/fg-native/src/section_tag.rs`](../crates/fg-native/src/section_tag.rs)、[`crates/fg-native/src/section_transaction.rs`](../crates/fg-native/src/section_transaction.rs)、[`crates/fg-native/src/document_patch.rs`](../crates/fg-native/src/document_patch.rs)、[`crates/fg-native/src/sections/workflow.rs`](../crates/fg-native/src/sections/workflow.rs)、[`crates/fg-native/src/repo_layout.rs`](../crates/fg-native/src/repo_layout.rs)、[`crates/fg-core/src/fs_atomic.rs`](../crates/fg-core/src/fs_atomic.rs)
> **关联规约**：[`15-generalized-taxonomy-hooks-and-loose-object-model.md`](15-generalized-taxonomy-hooks-and-loose-object-model.md)、[`16-large-tree-worktree-engine-and-fsmonitor.md`](16-large-tree-worktree-engine-and-fsmonitor.md)
> **领域治理规则**：`FGT-COR-001`、`FGT-PRF-001`、`FGT-STO-001`

---

## 1. 设计目标与纯净布局不变量

通过 `taxis init` 或 `taxis clone` 初始化的原生仓库在公共 `.taxis/` 目录下以 `.taxis/repo.txc` 承载全局/主工作树元数据；由 `taxis worktree add` 派生的每个**链接工作树**则在 `<common_dir>/projections/<wt_id>/` 下持有各自私有的 `HEAD`、`index.txi`、`workflow.txw` 与 `cache/worktree.txw`，从而在不互相覆盖头指针、暂存索引、派生侧车或进行中 `merge`/`cherry-pick`/`revert`/`rebase`/`stash` 状态的前提下共享 `REFS`/`CONF`/`META`/`OPLG`/`PROM`/`WKTR`、`objects/` 与 `.taxis-policy.{txp,seal}`。

### 1.1 原生 `.taxis/` 目录组成与主从分区
```text
<workspace>/
├── .taxis                      # 主工作树为目录；链接工作树为指向 projections/<wt_id>/ 的 gitdir 指针或目录
│   ├── repo.txc                # TAXC v2 二进制容器（共享元数据与主工作树 HEAD/INDX/WKFL 真源）
│   ├── repo.txc.lock           # ContainerFileLock 跨进程独占锁文件
│   ├── .taxis-policy.txp       # 加密二进制策略保险箱（严格 TXPF v4，HMAC-SM3 认证）
│   ├── .taxis-policy.seal      # 策略封印（绑定 META 16 字节 repo_id）
│   ├── objects/                # 共享内容寻址对象库（松散对象 + pack/idx/midx）
│   ├── journal/                # 崩溃恢复预写日志目录（JOURNAL_DIR_NAME = "journal"）
│   ├── projections/            # （按需）链接工作树私有状态分区
│   │   └── <wt_id>/
│   │       ├── commondir       # 指向公共 <common_dir>（统一经 resolve_common_dir 解析）
│   │       ├── gitdir          # 指向链接工作树入口位置
│   │       ├── HEAD            # 该工作树私有头指针（与主树 repo.txc HEAD 隔离）
│   │       ├── index.txi       # 该工作树私有 StagingIndex（二进制 INDX 载荷）
│   │       ├── workflow.txw    # 该工作树私有 WkflSection（merge/cherry-pick/rebase/prev_head）
│   │       └── cache/worktree.txw  # （按需）该工作树私有 TXWC v2 热侧车（TREE + UNTR）
│   ├── blackboard/             # （按需）Card 路径意图租约 <card_id>.intent.json
│   ├── quarantine/             # （按需）检疫隔离补丁与诊断现场
│   ├── cache/                  # （按需，可安全删除）派生加速热侧车（与 repo.txc 锁域隔离）
│   │   └── worktree.txw        # TXWC v2 热侧车（TREE + UNTR + FSMonitor 纪元，绑定 INDX SM3 指纹）
│   └── diagnostics/            # （按需）结构化运行诊断与分级日志回收（详见 docs/15）
│       ├── ops/                # 按日切分常规操作日志与 7d/14d 分级 GC 归档（.lzc）
│       └── anomalies/          # 异常事件及 ±3d 上下文免疫锚点追踪（windows.ndjson）
```

### 1.2 禁止产物不变量（由集成测试永久锁死）
[`tests/rust/test_native_purification_invariants.rs`](../tests/rust/test_native_purification_invariants.rs) 对完整生命周期（`init` → `config` → `add` → `commit` → `checkout -b` → `merge` → `tag` → `stash` → `remote` → `worktree` → `bundle` → `clone`）强制断言：
- 工作区根目录下**不存在** `.git` 目录或文件；
- `.taxis/` 目录内**不存在**以下 14 项 Git 布局产物：`.git`、`HEAD`、`refs`、`packed-refs`、`index`、`config`、`logs`、`hooks`、`worktrees`、`ORIG_HEAD`、`FETCH_HEAD`、`MERGE_HEAD`、`CHERRY_PICK_HEAD`、`REVERT_HEAD`；进行中的 `merge`、`cherry-pick`、`revert`、`rebase`、`bisect` 与切换前头指针均统一收口至 `repo.txc` 的可选 `WKFL` 节（`WkflSection`），工作区不落地松散 `rebase-merge` 目录。

---

## 2. TAXC v2 二进制物理格式（小端序）

所有整数字段均采用**小端序（Little-Endian）**编码，常量定义单一真源位于 [`crates/fg-native/src/constants.rs`](../crates/fg-native/src/constants.rs)。

```text
+----------------------------------------------------------------------+
| Header (HEADER_LEN = 24 bytes)                                       |
|   [0..4]   magic          : [u8; 4] = b"TAXC" (0x43584154 LE)        |
|   [4..6]   format_version : u16     = 2 (TAXC_FORMAT_VERSION)        |
|   [6..8]   flags          : u16     (bit 0: ZLIB_SECTIONS, bit 1: RO)|
|   [8..12]  section_count  : u32     (ceiling MAX_SECTION_COUNT = 64) |
|   [12..20] body_len       : u64     (table_end .. trailer_offset)    |
|   [20..24] reserved       : [u8; 4] = 0                              |
+----------------------------------------------------------------------+
| Section Table (section_count * SECTION_ENTRY_LEN = 28 bytes/entry)   |
|   Each entry (strictly sorted in ascending raw 4-byte tag order):    |
|     [0..4]   tag    : [u8; 4] (ASCII section tag)                    |
|     [4..12]  offset : u64     (absolute file offset, 8-byte aligned) |
|     [12..20] length : u64     (stored payload byte length)           |
|     [20..24] crc32c : u32     (CRC32C over stored payload bytes)     |
|     [24..28] flags  : u32     (bit 0: SECTION_FLAG_ZLIB)             |
+----------------------------------------------------------------------+
| Section Payloads (each starts on SECTION_ALIGNMENT = 8-byte boundary)|
+----------------------------------------------------------------------+
| Trailer (TRAILER_LEN = 8 bytes)                                      |
|   [0..4] table_crc32c   : u32 (CRC32C over Header + Section Table)   |
|   [4..8] trailing_magic : [u8; 4] = b"TAXC"                          |
+----------------------------------------------------------------------+
```

### 2.1 结构上限与防伪校验顺序
- **内存分配防伪上限**：`MAX_SECTION_COUNT = 64`、`MAX_RECORD_COUNT = 16 * 1024 * 1024`、`MAX_FIELD_LEN = 1 << 20`（1 MiB）、`MIN_CONTAINER_LEN = 32` 字节。
- **`ContainerView::parse` 固定六步闭环校验**（[`container.rs`](../crates/fg-native/src/container.rs)）：
  1. 总长度 $\ge 32$ 字节（`FileTooShort`）；
  2. 报头魔数 `TAXC`、版本号 `2`（`UnsupportedFormatVersion`）与 `section_count <= 64`；
  3. 溢出安全检查 `HEADER_LEN + section_count * 28 + body_len + TRAILER_LEN == bytes.len()`（`BodyLengthMismatch`）；
  4. 尾部 `table_crc32c` 校验 Header + Section Table 完整性及尾部魔数 `TAXC`（`TableCrcMismatch` / `BadTrailingMagic`）；
  5. 逐条解码节表，断言严格升序、无重复、偏移量 8 字节对齐、区间无重叠、对齐零填充及不越界（拒绝未支持压缩标志位）；
  6. 校验全部 8 个必选节齐备（`MissingSection`），仅 `IDMP` 与 `WKFL` 允许按需缺省。
- **零拷贝载荷读取**：`ContainerView<'a>` 借用原始字节切片，`payload(tag)` 在校验单节 `CRC32C` 后直接返回 `&'a [u8]`，无需额外载荷复制。

---

## 3. 十类闭环节表（`SectionTag`）

定义于 [`crates/fg-native/src/section_tag.rs`](../crates/fg-native/src/section_tag.rs)，未识别的 4 字节标签一律报 `UnknownDiscriminant` 拒绝跳过；除 `IDMP` 与 `WKFL` 外其余 8 个节均为必选（`SectionTag::is_mandatory()`）。所有整数与 OID 编解码显式校验 20 字节 SHA-1 长度，拒绝非 SHA-1 摘要静默截断。按磁盘原始字节升序排列：

| 节标签 | 必选 | 源码模块 | 存储内容与关键不变量 |
| :--- | :---: | :--- | :--- |
| **`CONF`** | 是 | `sections/conf.rs`<br>`sections/conf_codec.rs` | 有序多值配置表 `(section, subsection, name) -> value`（取代 `.taxis/config` INI）。`section`/`name` 归一化为 ASCII 小写，`subsection` 保留大小写；同键保序支持 `--get`（末值胜出）与 `--get-all`；兼存非 `HEAD` 符号引用 `symref.<ref>.target` 与内部 `ophead` 状态（不向 `taxis config` 用户输出暴露）。 |
| **`HEAD`** | 是 | `sections/head.rs` | 当前 `HEAD` 状态：`Symbolic { target }`（默认 `refs/heads/main`）或 `Detached(Oid)`。 |
| **`IDMP`** | 否 | `section_tag.rs` | Change-ID 到 Commit-ID 映射表；按需物化（可选节）。 |
| **`INDX`** | 是 | `sections/indx.rs` | 暂存区记录流（取代 DIRC `.git/index`），严格按 `(path bytes, stage)` 升序排列并在解码时复验以支撑二分查找。每条记录含路径、闭集 `FileMode`、20B `Oid`、`IndexStage`、1B 标志（`ASSUME_VALID` / `SKIP_WORKTREE` / `INTENT_TO_ADD`）及 **56 字节 `StatCache`**（`mtime_secs`/`mtime_nanos`/`ctime_secs`/`ctime_nanos`/`size`/`dev`/`ino`/`uid`/`gid`）。解码期校验路径防逃逸与稀疏目录尾 `/` 规则。 |
| **`META`** | 是 | `sections/meta.rs` | 不可变 16 字节随机 `repo_id`（不从路径派生，移动工作区不孤立外置库）、创建时间戳、`ObjectFormat::Sha1`（拒绝未知格式）、不可变 `RepoMode`（`Normal` / `Strict`）、`LayoutMode`（`Dev = 0` / `Release = 1`）与默认冲突展示模式。 |
| **`OPLG`** | 是 | `sections/oplog.rs` | 不可变操作日志 DAG 记录（含父指针、内容标识与留存上限边界校验），支撑 `taxis operation` / `taxis undo`。 |
| **`PROM`** | 是 | `sections/prom.rs` | 主干晋级提案账本（`PromotionRecord`、32 字节 challenge nonce、留存上限校验与审批状态）。 |
| **`REFS`** | 是 | `sections/refs.rs` | 有序引用表 `name -> (oid, peeled)`，同时承载 `refs/*` 及伪引用 `ORIG_HEAD`、`FETCH_HEAD`，支持按名删除与 CAS 原子推进（[`fg-topology/src/native_refs.rs`](../crates/fg-topology/src/native_refs.rs)）。 |
| **`WKFL`** | 否 | `sections/workflow.rs` | 原生进行中工作流状态（`WkflSection`，可选节；容器缺省时解码为 `WkflSection::default()`）。承载 `merge_heads`（上限 `MAX_WKFL_MERGE_HEADS = 4096`）、`merge_msg`、`cherry_pick_head`、`revert_head`、`rebase_head`、`rebase_state`、`prev_head` 与 `bisect_state`，长度前缀字节块受 `MAX_FIELD_LEN` 约束。 |
| **`WKTR`** | 是 | `sections/worktree_registry.rs`<br>`sections/worktree_record_ext.rs` | 已分配工作树登记表（路径、`WorktreeMode::{Virtual, Cow, Sparse, Full}`、`WorktreeTier`、范围前缀与全量标志），扩展编码支持 v1 分形元数据（`fractal_ref`、`projection_tier`、`exclude_patterns`、物化计数字节）与 v2 管理锁定元数据（`locked: bool`、`lock_reason`）。 |

---

## 4. 跨进程文件锁、单锁懒加载事务与原子落盘恢复

[`crates/fg-native/src/container_lock.rs`](../crates/fg-native/src/container_lock.rs)、[`crates/fg-native/src/section_transaction.rs`](../crates/fg-native/src/section_transaction.rs)、[`crates/fg-native/src/document_patch.rs`](../crates/fg-native/src/document_patch.rs) 与 [`crates/fg-core/src/fs_atomic.rs`](../crates/fg-core/src/fs_atomic.rs) 共同构成并发读写、零重编码事务与崩溃安全持久化层：

1. **选择性局部读取、公共目录解析与零拷贝会晤**：`RepoDocument::load_{meta,head_and_refs,conf,oplog,prom,wktr,wkfl,indx}_section` 仅解析目标节载荷；[`repo_view_locate.rs`](../src/bin/taxis_cmd/repo_view_locate.rs) 提供统一的 `resolve_common_dir` 解析公共容器目录；CLI 热路径通过 [`CachedTaxcState`](../src/bin/taxis_cmd/repo_view_cache.rs)（基于 `OnceLock`）在单个 [`RepoView`](../src/bin/taxis_cmd/repo_view.rs) 会话内至多读取一次 `repo.txc`（或链接工作树 `index.txi`），配合 `RepoView::index_cow` / `object_shared` 与 `IndxSection::into_entries` 消除冗余表克隆。
2. **跨进程独占锁 `ContainerFileLock`**（作用于 `.taxis/repo.txc.lock`）：
   - **Windows**：`acquire` 调用 Win32 `CreateFileW` + `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY)` 轮询退避至超时，释放时关闭句柄；`try_acquire` 仅单次即时尝试获取排他锁，遇到共享/锁冲突（`32 | 33`）立刻关闭句柄返回 `Ok(None)`，零休眠零重试；
   - **Unix/Linux**：`acquire` 调用 `flock(LOCK_EX | LOCK_NB)` 轮询至超时，`try_acquire` 在遇到 `WouldBlock | Interrupted` 时立刻返回 `Ok(None)`，`Drop` 时执行 `flock(LOCK_UN)`。
3. **单锁懒加载事务（`SectionTxn` / `MutationOutcome` / `RepoDocument::mutate_sections_atomic`）与非阻塞 Stat 回刷**：
   - 在单次 `ContainerFileLock` 持锁窗口内打开并解析 `repo.txc`，通过 `SectionTxn<'a>` 仅解码被访问的节并追踪脏标志；
   - 当闭包返回 `Err(_)`、`Ok(MutationOutcome::Unchanged(value))` 或未触及任何可变节时保证**零磁盘写入**；返回 `MutationOutcome::Commit(value)` 时仅编码脏节，未修改节按原样字节透传并重算节表与尾部 `CRC32C`（保留兼容单补丁入口 `SectionPatch` / `apply_section_patch_atomic`）；
   - 非阻塞变体 `RepoDocument::try_mutate_sections_atomic` 基于 `ContainerFileLock::try_acquire` 构建，若容器锁正被占用则立即返回 `Ok(None)`。[`try_refresh_index_stats`](../src/bin/taxis_cmd/native_index.rs) 借此在只读 `taxis status` 路径上以 `expected_oid + expected_mode` 守卫机会性回刷已越过 Racy 窗口的 `INDX` 64 位 `StatCache`（完整机制参见 [`16-large-tree-worktree-engine-and-fsmonitor.md`](16-large-tree-worktree-engine-and-fsmonitor.md)）。
4. **Windows `fs_atomic` 重试与 `WalJournal` 预写日志恢复**：
   - [`write_file_atomic`](../crates/fg-core/src/fs_atomic.rs) 先写 PID+原子序号唯一 sibling `.tmp` 文件，按需 `sync_all()` 并显式关闭句柄再执行 `fs::rename`，针对 Windows 共享/权限瞬态竞争（`PermissionDenied` 或 `raw_os_error` `5 | 32 | 33`）及 Unix `EINTR` 进行最多 `MAX_RENAME_RETRIES = 6` 次指数退避重试（2–64 ms），`sync = true` 时在 Unix 追加同步父目录；
   - [`WalJournal`](../crates/fg-storage/src/wal_journal.rs) 采用 12 字节 `TAXW` + 长度 + `CRC32C` 二进制帧，复用线程局部缓冲与追加文件句柄（`checkpoint()` 关闭并清理），`replay()` 安全裁断初始残缺魔数与尾部半写帧（`discarded_tail_bytes`）而拒绝篡改后的完整帧。
5. **`RepoConfig::load_global_only` 与 `CRATE-TOPOLOGY-01` 层边界**：
   - [`fg-index::config::RepoConfig::load_global_only`](../crates/fg-index/src/config.rs) 仅加载系统与用户层 Git 配置（跳过 `<git_dir>/config`），使 [`src/bin/taxis_cmd/config.rs`](../src/bin/taxis_cmd/config.rs) 与 `CachedTaxcState::load_config` 在原生仓库内以「全局层 + `repo.txc` `CONF` 节（过滤 `symref`/`ophead`）」合成有效配置，既屏蔽松散 `.taxis/config`，又保持 `fg-index`（L1）对 `fg-native`（L2）零依赖，满足 `taxis audit kernel --topology`（`CRATE-TOPOLOGY-01`）。

---

## 5. `Dev` 与 `Release` 物理布局模式（`repo_layout.rs`）

| 模式 | `LayoutMode` | 物理落盘位置 | 适用场景与特性 |
| :--- | :---: | :--- | :--- |
| **`taxis init --dev`** | `Dev (0)` | `<workspace>/.taxis/` 真实目录 | 本地开发与测试，工作区自包含；Windows 下尽力设置隐藏属性（失败不阻断初始化）。 |
| **`taxis init --release`** | `Release (1)` | 外置共享存储 `<store_root>/stores/<32-hex-repo-id>/`，工作区 `.taxis` 为 NTFS Junction（Windows）或符号链接（Unix） | 保护仓库数据不被上层清理误删；移动工作区后可通过 `taxis relocate` 修复链接指向。 |

- **分类与防静默覆盖**：`classify_workspace_entry` 使用 `symlink_metadata`（而非 `Path::exists`，因 Windows 孤立 Junction 对 `exists()` 返回 `true`），准确区分 `Absent`、`Directory`、`Linked { target }` 与 `OrphanedLink { target }`，供 `taxis doctor` 交叉校验 `META.layout_mode` 与磁盘实态是否一致。
