# 11. TAXC v2 原生二进制容器、节格式与 `.taxis/` 仓库布局规约

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`crates/fg-native/src/constants.rs`](../crates/fg-native/src/constants.rs)、[`crates/fg-native/src/container.rs`](../crates/fg-native/src/container.rs)、[`crates/fg-native/src/section_tag.rs`](../crates/fg-native/src/section_tag.rs)、[`crates/fg-native/src/document_patch.rs`](../crates/fg-native/src/document_patch.rs)、[`crates/fg-native/src/repo_layout.rs`](../crates/fg-native/src/repo_layout.rs)
> **领域治理规则**：`FGT-COR-001`、`FGT-PRF-001`、`FGT-STO-001`

---

## 1. 设计目标与纯净布局不变量

通过 `taxis init` 或 `taxis clone` 初始化的原生仓库以单一二进制容器 `.taxis/repo.txc` 承载全部仓库元数据，取代传统 Git 分散在多个松散文件与文本格式中的状态。

### 1.1 原生 `.taxis/` 目录组成
```text
<workspace>/
└── .taxis/                     # Dev 模式为真实目录；Release 模式为指向外置 store 的链接
    ├── repo.txc                # TAXC v2 二进制容器（全部结构化元数据单一真源）
    ├── repo.txc.lock           # ContainerFileLock 跨进程独占锁文件
    ├── .taxis-policy.txp       # 加密二进制策略保险箱（HMAC-SM3 认证）
    ├── .taxis-policy.seal      # 策略封印（绑定 META 16 字节 repo_id）
    ├── objects/                # 内容寻址对象库（松散对象 + pack/idx/midx）
    ├── journal/                # 崩溃恢复预写日志目录（JOURNAL_DIR_NAME = "journal"）
    ├── blackboard/             # （按需）Card 路径意图租约 <card_id>.intent.json
    ├── quarantine/             # （按需）检疫隔离补丁与诊断现场
    └── diagnostics/            # （按需）运行诊断记录
```

### 1.2 禁止产物不变量（由集成测试永久锁死）
[`tests/rust/test_native_purification_invariants.rs`](../tests/rust/test_native_purification_invariants.rs) 对完整生命周期（`init` → `config` → `add` → `commit` → `checkout -b` → `merge` → `tag` → `stash` → `remote` → `worktree` → `bundle` → `clone`）强制断言：
- 工作区根目录下**不存在** `.git` 目录或文件；
- `.taxis/` 目录内**不存在**以下 14 项 Git 布局产物：`.git`、`HEAD`、`refs`、`packed-refs`、`index`、`config`、`logs`、`hooks`、`worktrees`、`ORIG_HEAD`、`FETCH_HEAD`、`MERGE_HEAD`、`CHERRY_PICK_HEAD`、`REVERT_HEAD`。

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
  5. 逐条解码节表，断言严格升序、无重复、偏移量 8 字节对齐且不越界；
  6. 校验全部 8 个必选节齐备（`MissingSection`）。
- **零拷贝载荷读取**：`ContainerView<'a>` 借用原始字节切片，`payload(tag)` 在校验单节 `CRC32C` 后直接返回 `&'a [u8]`，无需额外载荷复制。

---

## 3. 九类闭环节表（`SectionTag`）

定义于 [`crates/fg-native/src/section_tag.rs`](../crates/fg-native/src/section_tag.rs)，未识别的 4 字节标签一律报 `UnknownDiscriminant` 拒绝跳过。按磁盘原始字节升序排列：

| 节标签 | 必选 | 源码模块 | 存储内容与关键不变量 |
| :--- | :---: | :--- | :--- |
| **`CONF`** | 是 | `sections/conf.rs`<br>`sections/conf_codec.rs` | 有序多值配置表 `(section, subsection, name) -> value`（取代 `.taxis/config` INI）。`section`/`name` 归一化为 ASCII 小写，`subsection` 保留大小写；同键保序支持 `--get`（末值胜出）与 `--get-all`；兼存非 `HEAD` 符号引用 `symref.<ref>.target`。 |
| **`HEAD`** | 是 | `sections/head.rs` | 当前 `HEAD` 状态：`Symbolic { target }`（默认 `refs/heads/main`）或 `Detached(Oid)`。 |
| **`IDMP`** | 否 | `section_tag.rs` | Change-ID 到 Commit-ID 映射表；按需物化，是唯一允许缺省的节。 |
| **`INDX`** | 是 | `sections/indx.rs` | 暂存区记录流（取代 DIRC `.git/index`），严格按 `(path bytes, stage)` 升序排列并在解码时复验以支撑二分查找。每条记录含路径、闭集 `FileMode`、20B `Oid`、`IndexStage`、1B 标志（`ASSUME_VALID` / `SKIP_WORKTREE` / `INTENT_TO_ADD`）及 **56 字节 `StatCache`**（`mtime_secs`/`mtime_nanos`/`ctime_secs`/`ctime_nanos`/`size`/`dev`/`ino`/`uid`/`gid`）。解码期校验路径防逃逸与稀疏目录尾 `/` 规则。 |
| **`META`** | 是 | `sections/meta.rs` | 不可变 16 字节随机 `repo_id`（不从路径派生，移动工作区不孤立外置库）、创建时间戳、`ObjectFormat::Sha1`（拒绝未知格式）、`LayoutMode`（`Dev = 0` / `Release = 1`）与默认冲突展示模式。 |
| **`OPLG`** | 是 | `sections/oplog.rs` | 不可变操作日志 DAG 记录（含父指针与内容标识校验），支撑 `taxis operation` / `taxis undo`。 |
| **`PROM`** | 是 | `sections/prom.rs` | 主干晋级提案账本（`PromotionRecord`、32 字节 challenge nonce 与审批状态）。 |
| **`REFS`** | 是 | `sections/refs.rs` | 有序引用表 `name -> (oid, peeled)`，同时承载 `refs/*` 及伪引用 `ORIG_HEAD`、`FETCH_HEAD`，支持按名删除与 CAS 原子推进（[`fg-topology/src/native_refs.rs`](../crates/fg-topology/src/native_refs.rs)）。 |
| **`WKTR`** | 是 | `sections/worktree_registry.rs` | 已分配工作树登记表（路径、`WorktreeMode::{Virtual, Cow, Sparse}`、`WorktreeTier`、范围前缀与全量标志）。 |

---

## 4. 跨进程文件锁与局部节原子更新

[`crates/fg-native/src/document_patch.rs`](../crates/fg-native/src/document_patch.rs) 与 [`container.rs`](../crates/fg-native/src/container.rs) 解决了并发读写与全量重编码问题：

1. **选择性局部读取**：`RepoDocument::load_{meta,head_and_refs,conf,oplog,wktr,indx}_section` 仅解析目标节的载荷，例如 `taxis ls-files` 只解码 `INDX`，不触碰 `OPLG`/`PROM`/`WKTR`。
2. **跨进程独占锁 `ContainerFileLock`**（作用于 `.taxis/repo.txc.lock`）：
   - **Windows**：调用 Win32 `CreateFileW` + `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY)` 轮询退避至超时，释放时关闭句柄；
   - **Unix/Linux**：调用 `flock(LOCK_EX | LOCK_NB)` 轮询至超时，`Drop` 时执行 `flock(LOCK_UN)`。
3. **零重编码局部节补丁（`SectionPatch` / `apply_section_patch_atomic`）**：
   - 在持锁状态下读取当前 `repo.txc`，仅编码 `SectionPatch` 中修改的节，其余未触及的节直接原样字节透传；
   - 重新计算节表与尾部 `CRC32C`，写入同目录临时文件后执行原子 `rename` 覆盖 `repo.txc`，消除并发丢更新（Lost Update）与崩溃半写风险。

---

## 5. `Dev` 与 `Release` 物理布局模式（`repo_layout.rs`）

| 模式 | `LayoutMode` | 物理落盘位置 | 适用场景与特性 |
| :--- | :---: | :--- | :--- |
| **`taxis init --dev`** | `Dev (0)` | `<workspace>/.taxis/` 真实目录 | 本地开发与测试，工作区自包含；Windows 下尽力设置隐藏属性（失败不阻断初始化）。 |
| **`taxis init --release`** | `Release (1)` | 外置共享存储 `<store_root>/stores/<32-hex-repo-id>/`，工作区 `.taxis` 为 NTFS Junction（Windows）或符号链接（Unix） | 保护仓库数据不被上层清理误删；移动工作区后可通过 `taxis relocate` 修复链接指向。 |

- **分类与防静默覆盖**：`classify_workspace_entry` 使用 `symlink_metadata`（而非 `Path::exists`，因 Windows 孤立 Junction 对 `exists()` 返回 `true`），准确区分 `Absent`、`Directory`、`Linked { target }` 与 `OrphanedLink { target }`，供 `taxis doctor` 交叉校验 `META.layout_mode` 与磁盘实态是否一致。
