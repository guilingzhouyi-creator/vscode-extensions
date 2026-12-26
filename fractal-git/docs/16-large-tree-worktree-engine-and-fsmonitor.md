# 16. 大型工作树四级加速引擎、`worktree.txw` 热侧车与 OS 原生 FSMonitor 规约

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`crates/fg-core/src/models/streaming_hash.rs`](../crates/fg-core/src/models/streaming_hash.rs)、[`crates/fg-core/src/models/streaming_hash_stats.rs`](../crates/fg-core/src/models/streaming_hash_stats.rs)、[`crates/fg-index/src/entry.rs`](../crates/fg-index/src/entry.rs)、[`crates/fg-index/src/attributes.rs`](../crates/fg-index/src/attributes.rs)、[`crates/fg-index/src/ignore.rs`](../crates/fg-index/src/ignore.rs)、[`crates/fg-index/src/ignore_compiled.rs`](../crates/fg-index/src/ignore_compiled.rs)、[`crates/fg-index/src/fs_enum.rs`](../crates/fg-index/src/fs_enum.rs)、[`crates/fg-index/src/fs_enum_win.rs`](../crates/fg-index/src/fs_enum_win.rs)、[`crates/fg-index/src/cache_tree.rs`](../crates/fg-index/src/cache_tree.rs)、[`crates/fg-index/src/untracked_cache.rs`](../crates/fg-index/src/untracked_cache.rs)、[`crates/fg-index/src/worktree_cache.rs`](../crates/fg-index/src/worktree_cache.rs)、[`crates/fg-native/src/container_lock.rs`](../crates/fg-native/src/container_lock.rs)、[`crates/fg-native/src/document_patch.rs`](../crates/fg-native/src/document_patch.rs)、[`src/bin/taxis_cmd/status_collect.rs`](../src/bin/taxis_cmd/status_collect.rs)、[`src/bin/taxis_cmd/daemon_fsmonitor.rs`](../src/bin/taxis_cmd/daemon_fsmonitor.rs)
> **关联规约**：[`11-taxc-native-container-and-repo-layout.md`](11-taxc-native-container-and-repo-layout.md)、[`12-cli-command-surface-daemon-ipc-and-protocols.md`](12-cli-command-surface-daemon-ipc-and-protocols.md)、[`15-generalized-taxonomy-hooks-and-loose-object-model.md`](15-generalized-taxonomy-hooks-and-loose-object-model.md)
> **领域治理规则**：`FGT-COR-001`、`FGT-IDX-001`、`FGT-PRF-001`、`FGT-SAF-001`、`FGT-STO-001`、`FGT-TRN-001`

---

## 1. 四级分层工作树状态加速架构总览

为使 `taxis status`、`taxis diff` 与工作树索引探测在万级单目录、十万级仓库、数 GiB 大文件及 Windows NTFS 高开销 syscall 场景下兼具 Git 字节级等价性与亚百毫秒级响应，引擎在 [`src/bin/taxis_cmd/status_collect.rs`](../src/bin/taxis_cmd/status_collect.rs) 中构建了**四级分层加速管道（Tier 0 → Tier 3）**，任一高层缓存出现指纹漂移、异常或边界不支持条件时均**闭环降级（Fail-Closed）**至下层精确校验，绝不输出错误状态。

```mermaid
flowchart TD
    Entry["taxis status / status_collect"] --> Stage0["读取 INDX / index.txi 排序 stage-0 并计算 SM3 指纹"]
    Stage0 --> LoadSidecar["加载 .taxis/cache/worktree.txw (TXWC v2)"]
    LoadSidecar --> Tier0Check{"Tier 0: FsMonitorGate 门控通过?"}

    Tier0Check -->|"通过 (instance_id + epoch 匹配)"| Tier0Fast["Tier 0: Daemon FSMonitor 增量快路径"]
    Tier0Fast -->|"仅探测 dirty_paths + dirty_dirs + 复用 UNTR"| Tier3Stat

    Tier0Check -->|"未启用 / 溢出 / 门控拒绝"| Tier1Head["Tier 1: HEAD vs INDX 流式比对 + TREE 子树剪枝"]
    Tier1Head --> Tier2Walk["Tier 2: 多深度 Work-Stealing + FindFirstFileExW + 4 桶 IgnoreMatcher"]
    Tier2Walk -->|"复用新鲜 UNTR 或扫描目录"| Tier3Stat["Tier 3: 64 位 Stat 过滤 + Racy Git 检查"]

    Tier3Stat -->|"Stat 命中且非 Racy"| Clean["Clean (跳过读取与哈希)"]
    Tier3Stat -->|"NeedsHash 候选"| HashPool["并行 run_hash_jobs + 单 64 KiB 缓冲流式 SHA-1"]
    HashPool -->|"内容一致且越过 Racy 窗口"| TryRefresh["非阻塞 try_acquire + try_mutate_sections_atomic 回刷 INDX Stat"]
    HashPool -->|"内容或模式变更"| ReportDirty["汇总 StatusEntry 输出"]
    TryRefresh --> SaveSidecar["原子更新 worktree.txw (TREE + UNTR + epoch)"]
    Clean --> SaveSidecar
    ReportDirty --> SaveSidecar
```

| 层级 | 核心机制 | 关键源码模块 | 消除的性能瓶颈 |
| :--- | :--- | :--- | :--- |
| **Tier 0** | 常驻守护进程 OS 原生 FSMonitor（Win32 `ReadDirectoryChangesW`）+ 50 ms Cookie 同步栅栏 | `daemon_fsmonitor*.rs`、`status_collect_fsmon.rs` | 跳过干净工作树的全量目录枚举与百万级 `lstat` |
| **Tier 1** | 独立热侧车 `.taxis/cache/worktree.txw`（`TXWC` v2：`TREE` 缓存树 + `UNTR` 未跟踪缓存） | `worktree_cache.rs`、`cache_tree.rs`、`untracked_cache.rs` | `HEAD` vs `INDX` 整子树 O(1) OID 剪枝；未改动目录免扫描 |
| **Tier 2** | 4 桶编译期 `IgnoreMatcher` + Win32 `FindFirstFileExW`（`LargeFetch`）+ 多深度 Work-Stealing | `ignore_compiled.rs`、`fs_enum_win.rs`、`status_walk_pool.rs` | 消除逐项 `stat` syscall、消除深度通配回溯与单根并发瓶颈 |
| **Tier 3** | 64 位 `EntryStat` + 整秒 Racy Git 防护 + 并行 64 KiB 流式 SHA-1 + 非阻塞 `try_lock` Stat 回刷 | `entry.rs`、`streaming_hash.rs`、`container_lock.rs`、`native_index.rs` | 消除 4 GiB 大小截断、O(文件大小) 峰值内存与只读路径锁等待 |

---

## 2. 64 位 `IndexEntry`/`EntryStat` 与非阻塞机会性 `INDX` Stat 回刷

### 2.1 全 64 位元数据无损映射与 4 GiB 悬崖消除

传统 DIRC 索引格式仅以 32 位存储文件大小，导致 $\ge 4\text{ GiB}$ 文件在 `st_size` 截断后反复触发全量重哈希。Taxis 在 [`crates/fg-index/src/entry.rs`](../crates/fg-index/src/entry.rs) 与 [`crates/fg-native/src/sections/indx.rs`](../crates/fg-native/src/sections/indx.rs) 中实现全字段 64 位无损映射：

| `fg-index` (`IndexEntry` / `EntryStat`) | `INDX` 56 字节 `StatCache` 线格式（小端序） | 语义说明 |
| :--- | :--- | :--- |
| `mtime_seconds: i64` | `mtime_secs: i64` (8 B) | 修改时间整秒（支持负纪元时间，Windows `FILETIME` 换算基准 `11_644_473_600` 秒） |
| `mtime_nanos: u32` | `mtime_nanos: u32` (4 B) | 修改时间纳秒小数部分（`0..1_000_000_000`） |
| `ctime_seconds: i64` | `ctime_secs: i64` (8 B) | 元数据变更/创建时间整秒 |
| `ctime_nanos: u32` | `ctime_nanos: u32` (4 B) | 元数据变更/创建时间纳秒小数部分 |
| `size: u64` | `size: u64` (8 B) | 64 位无截断逻辑字节长度，彻底消除 4 GiB 悬崖 |
| `dev: u64` / `ino: u64` | `dev: u64` (8 B) / `ino: u64` (8 B) | 设备号与 inode 号（Windows `FindFirstFileExW` 快路径置 `0` 并由比较器跳过零值） |
| *(容器保留)* | `uid: u32` (4 B) / `gid: u32` (4 B) | 归属标识（56 字节定长尾 `STAT_LEN = 56`） |

`StagingIndex::from_native_section` 与 `to_native_section`（[`src/bin/taxis_cmd/native_index.rs`](../src/bin/taxis_cmd/native_index.rs)）完整透传上述全部 64 位字段与 3 个标志位（`FLAG_ASSUME_VALID`、`FLAG_SKIP_WORKTREE`、`FLAG_INTENT_TO_ADD`）。

### 2.2 符号链接 `symlink_metadata` 修复与 `stat_matches` 判定矩阵

1. **干净已跟踪符号链接保护**：`checkout::worktree_stat`（[`src/bin/taxis_cmd/checkout.rs`](../src/bin/taxis_cmd/checkout.rs)）、`stage::is_tracked_entry_dirty` / `stage_single_file`（[`src/bin/taxis_cmd/stage.rs`](../src/bin/taxis_cmd/stage.rs)）与 `status_collect_probe::probe_worktree_stat`（[`src/bin/taxis_cmd/status_collect_probe.rs`](../src/bin/taxis_cmd/status_collect_probe.rs)）统一调用 `fs::symlink_metadata`（`lstat`）而非 `fs::metadata`，确保符号链接的 `size`/`mtime` 记录并比对链接本身而非目标文件；若遇到**断裂符号链接（Dangling Symlink）**或正常链接，均能正确命中 Stat 缓存而不误报删除或修改。
2. **`core.trustctime` 与非零 `dev`/`ino` 校验**（[`src/bin/taxis_cmd/status_collect_stat.rs`](../src/bin/taxis_cmd/status_collect_stat.rs)）：`stat_matches` 按以下顺序判定干净：
   - `live.size == staged.size`；
   - `staged.mtime` 非全零且 `(mtime_seconds, mtime_nanos)` 精确相等；
   - 仅当 `cfg.trust_ctime` 为真且索引与磁盘 `ctime` 均非全零时比对 `(ctime_seconds, ctime_nanos)`；
   - 仅当 `staged.ino != 0 && live.ino != 0` 与 `staged.dev != 0 && live.dev != 0` 时分别校验 `ino` 与 `dev`；
   - 满足 `!entry_is_racy_nanos(staged, cfg.index_timestamp)`。
3. **整秒 Racy Git 窗口与安全回刷窗口**：
   - `entry_is_racy_nanos` 强制执行整秒规则 `staged_sec >= idx_sec`（即文件修改时间落在写入索引同一秒或之后，无论亚秒纳秒差均视为 Racy，必须经流式 SHA-1 验证内容，防止同秒内等长覆写漏检）；
   - 流式验证判定 Clean 后，`status_collect_hash.rs` 通过 `is_outside_racy_window(live_stat, now_secs, stat_cfg.index_timestamp)` 校验 `live_stat.mtime_seconds < now_secs` 且（若存在 `index_timestamp`）`live_sec < idx_sec`，仅当已越过 Racy 窗口时才将该条目收集进 `StatRefreshUpdate` 队列，避免将仍在竞争窗口内的时间戳写回导致后续漏检。

### 2.3 非阻塞容器锁与机会性 `INDX` Stat 回刷

为使 `taxis status` 在多进程并发写入或只读挂载卷上永不阻塞、永不失败，[`crates/fg-native/src/container_lock.rs`](../crates/fg-native/src/container_lock.rs) 与 [`crates/fg-native/src/document_patch.rs`](../crates/fg-native/src/document_patch.rs) 新增非阻塞原语：

1. **`ContainerFileLock::try_acquire(path)`**：单次即时尝试获取排他锁（Windows 调用 `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY)` 并捕获 `ERROR_SHARING_VIOLATION (32) | ERROR_LOCK_VIOLATION (33)`；Unix 调用 `flock(LOCK_EX | LOCK_NB)` 并捕获 `WouldBlock | Interrupted`），遭遇竞争立即关闭句柄返回 `Ok(None)`，**零休眠、零重试**。
2. **`RepoDocument::try_mutate_sections_atomic(path, mutate)`**：仅在 `try_acquire` 成功时进入 `execute_locked_section_txn`，否则立即返回 `Ok(None)`。
3. **`try_refresh_index_stats(view, updates)`**（[`src/bin/taxis_cmd/native_index.rs`](../src/bin/taxis_cmd/native_index.rs)）：
   - 对链接工作树尝试 `ContainerFileLock::try_acquire(&git_dir.join("worktree.lock"))` 并原子更新 `index.txi`；对主工作树调用 `RepoDocument::try_mutate_sections_atomic` 仅修改 `INDX` 节（其余节原样字节透传）；
   - `apply_stat_updates` 强制校验 **`existing.oid == update.expected_oid && existing.mode == update.expected_mode`** 双重并发守卫，若期间 `add`/`checkout` 已变更该路径的 OID 或模式则静默跳过；
   - 若锁竞争或卷只读，函数返回 `Ok(false)` 静默放弃回刷，`status` 命令仍正常返回正确状态。

---

## 3. 单 64 KiB 缓冲三态流式 SHA-1 与二进制/行尾等价

### 3.1 `StreamCrlfMode` 与恒定 $O(1)$ 内存流式哈希

传统将大文件整体读入 `Vec<u8>` 再计算 `Blob` OID 的方式在处理数百 MiB 至数 GiB 文件时会引发显著内存峰值与页交换。[`crates/fg-core/src/models/streaming_hash.rs`](../crates/fg-core/src/models/streaming_hash.rs) 提供单 64 KiB 栈缓冲（`STREAM_HASH_BUF_BYTES = 65_536`）的恒定内存流式引擎 `hash_worktree_file_streaming_with_mode`：

| `StreamCrlfMode` | 触发条件（`repo_view.rs` / `attributes.rs`） | 流式行为 |
| :--- | :--- | :--- |
| **`Raw`** | `CrlfAction::Binary`（显式 `-text` 或未标记且 `core.autocrlf=false`） | 单遍 `stream_raw_pass` 读取并喂入 `Sha1`，零二次磁盘读取 |
| **`ForceCrlfToLf`** | `CrlfAction::Text`（显式 `text` 或 `eol=lf`/`eol=crlf`） | Pass 1 流式统计 `StreamTextStats` 并同步算得原始 `raw_oid`；若 `stats.crlf == 0` 直接返回 `raw_oid`；否则 `seek(0)` 进入 Pass 2 无条件将 `\r\n` 归一化为 `\n` |
| **`AutoCrlfToLf`** | `CrlfAction::Auto`（`text=auto` 或未标记且 `core.autocrlf=true \| input`） | Pass 1 同步完成全文件文本普查；仅当 `stats.crlf > 0 && !stats.looks_binary()` 时才**懒回调** `staged_has_crlf()` 读取 ODB，若暂存 Blob 不含 CRLF 再执行 Pass 2 |

> **说明**：`AutoCrlf::True` 与 `AutoCrlf::Input` 在进入对象库（worktree → ODB）方向上语义完全一致，均由 `attributes::auto_fallback` 映射为 `CrlfAction::Auto`，进而驱动 `StreamCrlfMode::AutoCrlfToLf`；而符号链接（`FileMode::Symlink`）在 `RepoView::worktree_blob_oid_streaming` 中经 `fs::read_link` 直接哈希目标路径字节，绝不执行行尾转换。

### 3.2 `StreamTextStats` 全文件二进制等价与 Pass-2 TOCTOU 防御

1. **全文件文本/二进制普查等价**：[`crates/fg-core/src/models/streaming_hash_stats.rs`](../crates/fg-core/src/models/streaming_hash_stats.rs) 中的 `StreamTextStats` 跨 64 KiB 块边界维护 `prev_ended_cr` 与 `last_byte`，在 `finish()` 时复现 Git `convert.c` 的孤立 `\r` 收尾与末尾 DOS EOF（`0x1a`）扣减逻辑，`looks_binary()` 采用完全等价的 `convert_is_binary` 谓词：
   $$\text{looks\_binary} \iff (\text{lone\_cr} > 0) \lor (\text{nul} > 0) \lor \big((\text{printable} \gg 7) < \text{nonprintable}\big)$$
   同时 `buffer_looks_binary`（`BINARY_SNIFF_BYTES = 8_000`）保留供前缀快速嗅探场景使用。
2. **懒 ODB `staged_blob_has_crlf`**：仅在 Pass 1 确认存在 `\r\n` 且非二进制文本后，才调用 `RepoView::staged_blob_has_crlf` 读取对象库并运行 `fg_index::blob_has_crlf`；对纯 LF、无 `\r\n` 或二进制大文件**零 ODB I/O**。
3. **Pass-2 TOCTOU 防御**：`hash_crlf_pass2` 先基于 Pass 1 统计的 `normalized_len = raw_len - stats.crlf` 写入 Git 头 `blob <normalized_len>\0`，再在流式剔除跨块 `\r\n` 的同时累计 `total_read` 与 `total_emitted`。结束时若 `total_read != raw_len || total_emitted != normalized_len`，说明文件在两遍流式读取窗口间被并发修改，立即返回 `FractalError::ObjectCodec` 拒绝输出伪造 OID。

### 3.3 并行哈希调度与 `diff_worktree.rs` 流式阈值

- **并行哈希池 `run_hash_jobs`**（[`src/bin/taxis_cmd/status_collect_hash.rs`](../src/bin/taxis_cmd/status_collect_hash.rs)）：设定 `PARALLEL_HASH_BYTE_THRESHOLD = 512 * 1024`（512 KiB）与 `MAX_HASH_WORKERS = 8`。当待哈希候选数 `jobs.len() >= 2` 且满足 `jobs.len() >= 4 || total_bytes >= 512 KiB` 时，通过 `std::thread::scope` 切分批次并行执行流式 SHA-1（如 4 个 10 MiB 大文件自动 4 核并行），否则单线程内联执行以规避线程创建开销。
- **`diff_worktree.rs` 流式阈值**（[`src/bin/taxis_cmd/diff_worktree.rs`](../src/bin/taxis_cmd/diff_worktree.rs)）：定义 `SMALL_DIFF_DIRECT_READ_BYTES = 1024 * 1024`（1 MiB）。对于 `--quiet` / `--stat` / `--name-only`、Racy 条目或尺寸 $> 1\text{ MiB}$ 的文件，先调用 `worktree_blob_oid_streaming` 在 64 KiB 恒定内存内排除内容未变的大文件，仅在确认内容变更且需生成正文 diff 时才加载载荷；仅 $\le 1\text{ MiB}$ 且非 Racy 的修改候选直接读取字节一次完成比对与渲染。

---

## 4. 4 桶编译期 `IgnoreMatcher`、Win32 `FindFirstFileExW` 与多深度 Work-Stealing

### 4.1 4 桶 `CompiledIgnoreBucketIndex` 与转义尾随空白

在包含数千条规则或数万个文件的仓库中，对每个路径线性逆序扫描全量 `.gitignore` 规则会导致 $O(N \cdot R)$ CPU 消耗。[`crates/fg-index/src/ignore_compiled.rs`](../crates/fg-index/src/ignore_compiled.rs) 将每条规则按其原始 0-based `rule_idx: u32` 编译索引进四个互不重叠的桶：

| 桶字段 | 收录条件 | 查找复杂度 | 优先级保证 |
| :--- | :--- | :--- | :--- |
| **`exact_basenames`** | 非锚定、无 `/`、无通配元字符（`* ? [ ] \`）的字面基名 | $O(1)$ HashMap | 桶内 `Vec<u32>` 严格升序；逆序扫描遇到首个 `rule_base_matches` 且匹配 `directory_only` 的索引即终止 |
| **`exact_rel_paths`** | 锚定（或含 `/`）且全路径段均为字面量的相对路径 | $O(1)$ HashMap | 逆序扫描匹配 `directory_only` 后立即终止 |
| **`pure_suffixes`** | 非锚定 `*.<literal_ext>`（后缀无 `.` 及通配元字符） | $O(1)$ HashMap | 仅当基名含 `.` 时查表并校验 `rule_base_matches` |
| **`wildcard_rules`** | 含 `**`、`?`、`[...]` 或嵌套通配的其余规则 | 窄范围扫描 | 当 `idx <= best_idx` 时立刻 `break`，跳过所有低优先级旧规则 |

- **严格后匹配胜出（Last-Match-Wins）**：`CompiledIgnoreBucketIndex::match_rule` 在四个桶间维护全局 `best_idx: Option<u32>`，取最大 `rule_idx` 决定最终 `ignored = !rule.negated`；目录遍历采用 `IgnoreMatcher::load_root` 配合进入子目录时增量 `add_file`（仅当存在 `.gitignore` 时克隆，否则通过 `Arc::clone` 零拷贝共享父目录 `IgnoreMatcher`）与退出时 `truncate_rules` 回滚。
- **转义尾随空白精确解析**：[`crates/fg-index/src/ignore.rs`](../crates/fg-index/src/ignore.rs) 中的 `trim_unescaped_trailing_whitespace` 剥离 `\r` 与未被转义的尾随空格/制表符，但统计空白前的连续反斜杠数量——若为**奇数个反斜杠**（如 `foo\ `），则保留该尾随空白以精确匹配以空格结尾的路径，而偶数个反斜杠（如 `baz\\ `）则正确剥离尾随空格。

### 4.2 零外部依赖 Win32 `FindFirstFileExW` 与 POSIX 竞态容错

1. **Windows 零 `stat` 批量目录枚举**（[`crates/fg-index/src/fs_enum_win.rs`](../crates/fg-index/src/fs_enum_win.rs)、[`crates/fg-index/src/fs_enum_win_ffi.rs`](../crates/fg-index/src/fs_enum_win_ffi.rs)）：
   - 直接声明 `kernel32` FFI 并通过编译期静态断言 `assert!(std::mem::size_of::<Win32FindDataW>() == 592)` 锁死 `WIN32_FIND_DATAW` ABI 布局；
   - 以 `FindExInfoBasic (1)`（跳过 8.3 短文件名填充）与 `FIND_FIRST_EX_LARGE_FETCH (0x0000_0002)`（内核大缓冲预取）调用 `FindFirstFileExW`，一次性取回文件名、属性、64 位大小与 `ftCreationTime`/`ftLastWriteTime`，使 Windows 工作树遍历无需对每个文件额外发起 `CreateFile`/`GetFileInformationByHandle`；
   - **重解析点隔离**：`classify_find_attributes` 检查 `FILE_ATTRIBUTE_REPARSE_POINT (0x0000_0400)` 与 `dw_reserved0` 的 `REPARSE_TAG_NAME_SURROGATE_BIT (0x2000_0000)`（对应 Win32 `IsReparseTagNameSurrogate`，涵盖 `IO_REPARSE_TAG_SYMLINK` 与 `IO_REPARSE_TAG_MOUNT_POINT` Junction），凡名称代理重解析点一律标记 `is_symlink = true, is_dir = false`，绝不跟随穿越；
   - **长路径与输入安全**：`build_search_pattern_wide` 拒绝含内部 NUL 字节的路径；当绝对路径 UTF-16 长度达到 `LONG_PATH_THRESHOLD = 240` 且尚未带 `\\?\` 或 `\\.\` 前缀时，先经 `normalize_abs_path` 折叠 `.` 与 `..`，再自动拼接 `\\?\`（或网络路径 `\\?\UNC\`）超长路径前缀。
2. **POSIX 并发删除容错**：[`crates/fg-index/src/fs_enum.rs`](../crates/fg-index/src/fs_enum.rs) 的 `for_each_dir_entry_posix` 在 `read_dir` 迭代与单条 `build_posix_entry` 期间遇到 `ErrorKind::NotFound` 时仅跳过该已消失条目继续扫描，避免后台构建并发删临时文件导致整目录遍历中断。

### 4.3 多深度 Work-Stealing、零排序探测与语义防护

1. **无死锁 Panic-Safe Work-Stealing 池 `run_dir_work_queue`**（[`src/bin/taxis_cmd/status_walk_pool.rs`](../src/bin/taxis_cmd/status_walk_pool.rs)）：
   - 采用 `SharedQueue`（`Mutex<VecDeque<T>> + active_workers + aborted`）与 `Condvar` 实现最多 `MAX_WALK_WORKERS = 8` 线程的多深度动态窃取，使单巨型根目录或深层树也能在全层级扇出至全部 CPU 核心；
   - 每个工作线程处理目录后通过 `spawned.pop()` **保留一个子目录在本地栈续跑**，仅将其余兄弟子目录 `push_siblings` 推入共享队列以降低锁竞争；
   - `ActiveWorkerGuard` 实现 RAII `Drop`：若工作闭包 panic，析构函数自动调用 `mark_aborted()` 递减 `active_workers` 并广播唤醒所有等待线程，杜绝池死锁；支持外部 `AtomicBool` 早停信号。
2. **零排序 `ControlFlow::Break(())` 早停探测**：在 `-unormal` 模式下遇到无任何已跟踪子路径的未跟踪目录时，`contains_untracked_file_scoped`（[`src/bin/taxis_cmd/status_untracked.rs`](../src/bin/taxis_cmd/status_untracked.rs)）跳过排序，直接用 `for_each_dir_entry_fast` 流式扫描并在命中第一个非忽略文件时立即返回 `ControlFlow::Break(())`（根节点直属多子目录扇出时通过 `AtomicBool` 广播早停）。
3. **三段式 Pathspec 剪枝**：[`src/bin/taxis_cmd/status_untracked_untr.rs`](../src/bin/taxis_cmd/status_untracked_untr.rs) 定义 `dir_intersects_pathspecs`（不相交目录整棵剪枝，不读盘）、`dir_fully_covered_by_pathspecs`（决定 `-unormal` 是否允许折叠未跟踪目录，部分覆盖目录必须继续下探）与 `path_matches_pathspecs`（叶节点精确过滤），全面适配 `-uno`（`UntrackedMode::No`）、`-unormal`（`Normal`）与 `-uall`（`All`）。
4. **目录替换（`' D'`）与符号链接祖先隔离**：若磁盘上用真实目录替换了索引中已跟踪的常规文件，统一遍历将其保留为未命中（`seen == false`），随后 `probe_unseen_staged` -> `probe_worktree_stat` 检测到 `metadata.file_type().is_dir()` 并与目录内部未跟踪文件一起正确报告为 `' D'` + `?? <dir>/...`；同时 `has_symlink_ancestor` 确保位于符号链接目录之下的任何已跟踪路径均判定为 `Missing`（`' D'`），绝不穿透工作树外路径。

---

## 5. 独立热侧车 `.taxis/cache/worktree.txw`（`TXWC` v2：`TREE` + `UNTR`）

### 5.1 物理存储定位与 `TXWC` v2 二进制线格式

`.taxis/cache/worktree.txw`（链接工作树位于 `<git_dir>/cache/worktree.txw`）是**完全可删除、纯派生加速、与 `repo.txc` 锁域彻底隔离**的热侧车文件，由 [`crates/fg-index/src/worktree_cache.rs`](../crates/fg-index/src/worktree_cache.rs) 定义，全部整数字段采用小端序编码：

```text
+-----------------------------------------------------------------------------+
| Header (HEADER_BYTES = 56 bytes)                                            |
|   [0..4]    magic                   : [u8; 4]  = b"TXWC" (TXWC_MAGIC)       |
|   [4..6]    version                 : u16      = 2 (TXWC_VERSION)           |
|   [6..8]    flags                   : u16      (bit 0: TREE, bit 1: UNTR)   |
|   [8..40]   bound_index_fingerprint : [u8; 32] (SM3 索引全字段绑定摘要)     |
|   [40..48]  monitor_instance_id     : u64      (FSMonitor 运行时实例 nonce) |
|   [48..56]  last_fsmonitor_epoch    : u64      (侧车生成时的单调监视纪元)   |
+-----------------------------------------------------------------------------+
| Optional TREE Payload (when flags & FLAG_TREE_PRESENT != 0)                 |
|   CacheTreeNode recursive tree (dir_name, entry_count: i32, opt_oid, kids)  |
+-----------------------------------------------------------------------------+
| Optional UNTR Payload (when flags & FLAG_UNTR_PRESENT != 0)                 |
|   UntrackedCache (fs_mtime_verified, global_exclude_hash, BTreeMap dirs)    |
+-----------------------------------------------------------------------------+
| Trailer (TRAILER_BYTES = 4 bytes)                                           |
|   [len-4..len] crc32c               : u32      (Castagnoli 0x82F6_3B78)     |
+-----------------------------------------------------------------------------+
```

- **11 字段密码学索引指纹（`bound_index_fingerprint`）**：`WorktreeSidecarCache::compute_index_fingerprint` 使用独立域分离标签 `b"TXWC-INDX-FP-V2\0"` 与条目总数 `u64`，逐条将 `IndexFingerprintInput` 的全部 11 个字段（`path`、`mode`、`oid` 算法标签与字节、`size`、`mtime_secs`、`mtime_nanos`、`ctime_secs`、`ctime_nanos`、`dev`、`ino`、`flags`）喂入 `Sm3Hasher`。任意 `mode`、`ctime`、`dev`、`ino` 或 `assume_valid`/`skip_worktree`/`intent_to_add` 标志变化都会立即使旧侧车指纹失效。
- **机会性 Stat 回刷指纹同步**：当 `try_refresh_index_stats` 成功把干净条目的新 Stat 写回 `INDX` 时，`status_collect` 通过 `compute_stage_zero_fingerprint(&stage_zero, &pass.refreshed_clean)` 将新 Stat 叠加进侧车绑定指纹，使下次运行（Run 2）直接热命中 `worktree.txw` 无需重建。

### 5.2 `TREE` 缓存树与 `UNTR` 未跟踪目录缓存

1. **`CacheTreeNode`（`TREE`）**（[`crates/fg-index/src/cache_tree.rs`](../crates/fg-index/src/cache_tree.rs)、[`src/bin/taxis_cmd/status_sidecar.rs`](../src/bin/taxis_cmd/status_sidecar.rs)）：
   - 每个目录节点保存 `dir_name`、子树 stage-0 条目总数 `entry_count: i32`（失效为 `-1`）、预计算 `tree_oid: Option<Oid>` 与按 `dir_name` 严格字典序排列的子节点 `children`；
   - `build_subtree` 兼容稀疏目录叶子（`sparse_cache_tree_leaf`），且任一子节点无效时自动将父节点 `any_invalid` 置为 `-1` 向上传播，保证部分失效子树不会被误复用；
   - 解码强制校验最大深度 `MAX_CACHE_TREE_DEPTH = 128`、单节点最大子目录数 `MAX_CACHE_TREE_CHILDREN = 65_536` 与子节点严格升序；
   - 在 `compare_head_tree_to_index_slice`（[`src/bin/taxis_cmd/status_collect.rs`](../src/bin/taxis_cmd/status_collect.rs)）中，当 `HEAD` 树条目（含根树）的 `tree_oid` 与阶段 0 切片跨度 `span_len` 同时匹配 `CacheTreeNode` 时，**$O(1)$ 跳过整棵子树的全部 ODB 树对象读取与路径比对**。
2. **`UntrackedCache`（`UNTR`）**（[`crates/fg-index/src/untracked_cache.rs`](../crates/fg-index/src/untracked_cache.rs)、[`src/bin/taxis_cmd/status_sidecar_untr.rs`](../src/bin/taxis_cmd/status_sidecar_untr.rs)）：
   - **文件系统目录 `mtime` 可靠性探针**：`probe_fs_mtime_reliability` 在缓存目录下创建临时探测目录并先后创建/删除探测文件（若粗粒度时钟如 Windows 默认 15.6 ms tick 下初始时间未推进，则单次休眠 `25 ms` 后删文件复测），由 `ProbeDirCleanup` RAII 自动清理，结果记入 `fs_mtime_verified`；
   - **全局忽略与配置摘要（`TXWC-GLOBAL-EXCL-V2\0`）**：`compute_global_exclude_hash` 对根 `.gitignore`、`common_dir/info/exclude`、`core.excludesFile`、根 `.gitattributes`、`common_dir/info/attributes` 以及 `core.autocrlf`、`core.trustctime`、`core.fileMode` 三个状态敏感配置开关统一计算 SM3 摘要；
   - **祖先忽略变更传播**：每个 `UntrDirRecord` 记录目录 `mtime`、局部 `.gitignore` `mtime` 与 SM3 内容摘要、`untracked_entries`、`subdirs` 与 `valid` 标志；遍历时一旦检测到祖先目录 `.gitignore` 变更，`ancestor_ignore_changed` 标记一路向子目录传播，禁止直接复用后代 `UNTR` 缓存；解码上限为 `MAX_UNTR_DIRS = 262_144`、`MAX_ENTRIES_PER_DIR = 262_144`。

### 5.3 Fail-Closed 安全边界与原子持久化

`WorktreeSidecarCache::load_if_valid` 对损坏、截断、版本不符、未知标志位、Castagnoli `CRC32C` 不匹配、解码残留尾字节或 `bound_index_fingerprint` 不一致的任何输入一律返回 `None`，静默丢弃并在线重建，**绝不阻塞工作流程，也绝不写入或污染权威容器 `repo.txc`**。落盘时经 `save_atomic` 调用 `write_file_atomic(path, &encoded, true)` 同步落盘并原子重命名。

---

## 6. 常驻守护进程 OS FSMonitor（`ReadDirectoryChangesW`）与 `FSMN` 增量门控

### 6.1 零依赖 Win32 重叠 `ReadDirectoryChangesW` 与 IRP 生命周期安全

当 `taxis daemon` 运行时，`DaemonHotSession` 为工作树启动后台 `DaemonFsMonitor`（[`src/bin/taxis_cmd/daemon_fsmonitor.rs`](../src/bin/taxis_cmd/daemon_fsmonitor.rs)）。Windows 实现（[`src/bin/taxis_cmd/daemon_fsmonitor_win.rs`](../src/bin/taxis_cmd/daemon_fsmonitor_win.rs)、[`src/bin/taxis_cmd/daemon_fsmonitor_win_ffi.rs`](../src/bin/taxis_cmd/daemon_fsmonitor_win_ffi.rs)）零外部 crate 封装 `kernel32` 重叠异步监视：

- **句柄与事件契约**：以 `FILE_LIST_DIRECTORY (0x0001)`、`FILE_SHARE_ALL (0x0007)`、`FILE_OPEN_FLAGS = 0x4200_0000`（`FILE_FLAG_OVERLAPPED | FILE_FLAG_BACKUP_SEMANTICS`）打开工作树根目录，并创建 **manual-reset** 事件句柄（`CreateEventW(..., 1, 0, ...)`）绑定至 `Overlapped.h_event`；每次投递 `ReadDirectoryChangesW(..., WATCH_NOTIFY_FILTER = 0x011F, lpBytesReturned = NULL, ...)` 前先 `ResetEvent`，复用 64 KiB 4 字节对齐缓冲（`NOTIFY_BUF_U32_LEN = 16_384`）。
- **RAII `InFlightIrpGuard` 防悬垂指针**：线程退出或 `WindowsWatchStop` 析构触发 `StopEventHandle` 时，`InFlightIrpGuard::drop` 在栈上 `Overlapped` 与 `buffer` 释放之前强制执行 `CancelIoEx` + `GetOverlappedResult(..., bWait = 1)` 排空内核在途 IRP，彻底消除异步内核写栈内存的 UB 风险（`FGT-SAF-001`）。
- **Fail-Closed 记录解析**：`parse_notify_records` 严格校验 12 字节最小头、偶数 UTF-16 字节长度、`next_offset` 单调递增与边界范围，任何越界、畸形 UTF-16 或 `bytes_transferred == 0`（内核通知缓冲溢出）均调用 `state.mark_overflow()` 清空事件队列并推进 `overflow_epoch`。内部路径 `.taxis/`、`.git/`、`.worktrees/` 由 `is_ignored_watch_rel_path` 过滤不入日志。

### 6.2 实例 Nonce、50 ms Cookie 同步栅栏与 IPC 协议

1. **SplitMix64 实例 Nonce**：每次启动监视器时，`generate_monitor_instance_id`（[`src/bin/taxis_cmd/daemon_fsmonitor_cookie.rs`](../src/bin/taxis_cmd/daemon_fsmonitor_cookie.rs)）将当前纳秒时间戳、左旋 32 位进程 PID 与递增序列号经 SplitMix64 混合生成非零 `u64` `monitor_instance_id`，确保 daemon 重启后立即令旧纪元失效。
2. **50 ms Cookie 同步栅栏（`sync_cookie_barrier`）**：为消除刚写入工作树文件后立即执行 `taxis status` 时内核通知尚在排队导致的漏报，daemon 在响应查询前于工作树（优先 `.taxis/.fsmon-cookie-<pid>-<seq>`）创建并删除一次性 cookie 文件，通过 `Condvar::wait_timeout_while` 最多等待 `COOKIE_BARRIER_TIMEOUT_MS = 50` ms 直至 `ReadDirectoryChangesW` 事件线程回传该 cookie；超时、停用或期间发生溢出均立刻返回 `full_rescan_required = true`。
3. **IPC 消息面**（[`crates/fg-transport/src/ipc.rs`](../crates/fg-transport/src/ipc.rs)、[`src/bin/taxis_cmd/daemon_cli_bridge.rs`](../src/bin/taxis_cmd/daemon_cli_bridge.rs)）：CLI 通过 `try_query_daemon_fsmonitor`（超时 `FSMONITOR_BRIDGE_TIMEOUT_MS = 150` ms）发送 `IpcMessage::QueryFsMonitorDirty { monitor_instance_id, since_epoch }`，接收 `IpcMessage::FsMonitorDirtyReply { active, monitor_instance_id, current_epoch, full_rescan_required, dirty_paths, dirty_dirs }`。当 daemon 未启动时直接静默返回 `None`。

### 6.3 `FsMonitorGate` 增量门控条件

[`src/bin/taxis_cmd/status_collect_fsmon.rs`](../src/bin/taxis_cmd/status_collect_fsmon.rs) 中的 `can_use_fsmonitor_fast_path` 仅在以下条件**全部满足**时才放行 Tier 0 增量路径，任一不满足即回退至标准全工作树扫描：

- 请求未携带 `pathspecs`、仓库无合并冲突（`!has_conflicts`）且未指定 `-uall`（`UntrackedMode::Normal` 或 `No`）；
- 上次侧车持有非零 `(prev_instance_id, prev_epoch)` 且与 daemon 返回的 `monitor_instance_id` 精确一致；
- `fs_delta.active && !fs_delta.full_rescan_required`（内核与内存日志未溢出；日志容量上限 `MAX_DIRTY_RECORDS = 16_384`）；
- 增量条目总量满足 `dirty_paths.len() + dirty_dirs.len() < MAX_FSMONITOR_DIRTY_ENTRIES (512)`；
- 存在有效 `prev_untr`、根记录 `""` 存在且 `prev_untr.global_exclude_hash == global_exclude_hash`；
- 所有 `dirty_paths` **均未触及控制文件**（`.gitignore` / `.gitattributes`，Windows 忽略大小写）且**均非现有目录或 `untr.dirs` 已知目录键**（防止目录重命名或目录/文件类型替换遗漏子树变化）。

---

## 7. Windows NTFS 实测回归基线与差分集成测试

### 7.1 `taxis-ast.exe` vs `git.exe` 端到端实测基线

在 Windows NTFS 工作区上的实测回归结果如下（`taxis-ast.exe` 发布构建 vs 同机原生 `git.exe`，隔离环境变量消除外围配置干扰）：

| 测试场景 | 优化前基线 | 优化后实测（`taxis-ast.exe`） | 对比原生 `git.exe` | 关键加速归因 |
| :--- | :---: | :---: | :---: | :--- |
| **自举 `fractal-git` 仓库**<br>（676+ 已跟踪文件，2,979 松散对象） | 197–254 ms | **96.57 ms**（热态）<br>冷态 171.62 ms / pathspec 91.21 ms<br>（`worktree.txw = 18,009 B`） | 91.08 ms | `TREE` 子树剪枝 + `UNTR` 缓存 + `FindFirstFileExW` |
| **场景 B**：未跟踪子目录含 +2,000 个被忽略 `.tmp` | — | **87.37 ms** | 89.36 ms | 4 桶 `CompiledIgnoreBucketIndex` + `ControlFlow::Break(())` |
| **场景 C**：4 × 10 MiB = 40 MiB `touch` 未改动<br>（Run 1 验证回刷 → Run 2 热缓存） | 151.27 → 153.17 ms | **126.99 → 52.78 ms** | 184.87 → 85.10 ms | 并行 64 KiB 流式 SHA-1 + 非阻塞 `try_lock` 回刷 `INDX`（快 **1.61×**） |
| **场景 D**：4 × 10 MiB = 40 MiB 等长 1 字节编辑 | 158.88 ms | **87.99 ms** | 178.93 ms | 4 核并行 64 KiB 流式 SHA-1（快 **2.03×**） |
| **场景 E**：单目录 10,000 文件巨石 `mega/` | — | 冷态 98.17 ms / 热态 **90.57 ms** | 86.23 ms（UNTR 82.15 ms） | `FindFirstFileExW` `LargeFetch` + 多深度 Work-Stealing |

### 7.2 集成测试守卫矩阵

上述全部语义等价性与故障闭环由以下两组独立 Rust 集成测试套件永久锁定：

1. [`tests/rust/test_status_large_tree_parity.rs`](../tests/rust/test_status_large_tree_parity.rs)：与系统 `git` 逐行差分比对 `status --porcelain` 输出，覆盖混合 `.gitignore` 否定规则与大型被忽略子目录（`test_mixed_gitignore_negation_and_giant_ignored_subdir_parity`）、Pathspec 三段式剪枝与 `-uno`/`-unormal`/`-uall`（`test_pathspec_pruning_and_untracked_modes_parity`）、同秒 Racy Git 编辑（`test_racy_git_same_second_edit_parity`）以及二进制 NUL 嗅探与 CRLF 归一化（`test_binary_sniff_and_crlf_normalization_parity`）。
2. [`tests/rust/test_large_file_streaming_and_cache.rs`](../tests/rust/test_large_file_streaming_and_cache.rs)：验证 $> 4\text{ GiB}$ `IndexEntry` 64 位长度与指纹往返（`test_64bit_index_entry_over_4gib_and_fingerprint`）、12 MiB 大二进制文件流式验证与 `INDX` Stat 回刷（`test_large_binary_streaming_and_indx_stat_refresh`）、`worktree.txw` 损坏与指纹篡改的 Fail-Closed 恢复（`test_worktree_txw_corruption_and_tamper_fail_closed_recovery`）以及暂存/修改后的 `TREE` 缓存树失效传播（`test_cache_tree_invalidation_after_stage_and_modify`）。
