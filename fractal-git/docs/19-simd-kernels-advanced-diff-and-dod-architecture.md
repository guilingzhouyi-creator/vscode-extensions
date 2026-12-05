# 19. 零依赖 SIMD 内核、VSCode 同构多阶段差分、DOD 内存布局与搬移感知归约/合并架构

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`crates/fg-core/src/simd/`](../crates/fg-core/src/simd/mod.rs)、[`crates/fg-core/src/math.rs`](../crates/fg-core/src/math.rs)、[`crates/fg-core/src/models/streaming_hash_stats.rs`](../crates/fg-core/src/models/streaming_hash_stats.rs)、[`crates/fg-pools/src/morsel_pool.rs`](../crates/fg-pools/src/morsel_pool.rs)、[`crates/fg-native/src/sections/indx_flat.rs`](../crates/fg-native/src/sections/indx_flat.rs)、[`crates/fg-algorithms/src/diff/`](../crates/fg-algorithms/src/diff/mod.rs)、[`crates/fg-algorithms/src/merge/text_merge_moves.rs`](../crates/fg-algorithms/src/merge/text_merge_moves.rs)、[`crates/fg-gate/src/audit_engine/hygiene_expert/secrets.rs`](../crates/fg-gate/src/audit_engine/hygiene_expert/secrets.rs)、[`src/bin/taxis_cmd/diff_advanced_render.rs`](../src/bin/taxis_cmd/diff_advanced_render.rs)、[`src/bin/taxis_cmd/bench_simd.rs`](../src/bin/taxis_cmd/bench_simd.rs)
> **关联规约**：[`05-advanced-algorithms-and-poset-mathematics.md`](05-advanced-algorithms-and-poset-mathematics.md)、[`16-large-tree-worktree-engine-and-fsmonitor.md`](16-large-tree-worktree-engine-and-fsmonitor.md)、[`17-dag-revset-sieve-cache-and-distribution-guide.md`](17-dag-revset-sieve-cache-and-distribution-guide.md)
> **领域治理规则**：`FGT-ALG-001`、`FGT-COR-001`、`FGT-GAT-001`、`FGT-OBJ-001`、`FGT-PRF-001`、`FGT-SAF-001`、`FGT-STO-001`

---

## 一、 `fg-core::simd` 零依赖运行时 SIMD 分发与内核矩阵

[`crates/fg-core/src/simd/mod.rs`](../crates/fg-core/src/simd/mod.rs) 基于纯 Rust 标准库 `std::arch` 构建零外部 crate 依赖的硬件加速原语层。全局静态 `CAPS: OnceLock<CpuCaps>` 在首次调用 [`cpu_caps()`](../crates/fg-core/src/simd/mod.rs) 时探测并缓存宿主 CPU 能力：

- **x86_64 运行时探测**：通过 `std::arch::is_x86_feature_detected!` 探测 `sse2`、`ssse3`、`sse4.2`、`pclmulqdq` 与 `avx2`；
- **AArch64 运行时探测**：`CpuCaps::neon` 经 `is_aarch64_feature_detected!("neon")` 探测，CRC32C 路径独立经 `is_aarch64_feature_detected!("crc")` 探测；
- **安全与回退不变量**：全部 `unsafe` `#[target_feature]` 内核均受前置 `cpu_caps()` 门控与最小载荷长度守卫保护；不支持目标（或短尾部切片）自动落入逐位等价的 SWAR / 标量实现。

| 子模块与导出符号 | 物理源码 | 硬件加速分级与回退路径 | 关键常量与算法机制 | 核心消费方 |
| :--- | :--- | :--- | :--- | :--- |
| **`crc32c`**<br>`crc32c`、`crc32c_extend`、`Crc32cHasher` | [`checksum.rs`](../crates/fg-core/src/simd/checksum.rs)<br>[`checksum_intel.rs`](../crates/fg-core/src/simd/checksum_intel.rs) | 1) x86 `sse4.2 + pclmulqdq`（`>= 1024 B`）<br>2) x86 单流 `sse4.2`<br>3) AArch64 `crc`（`__crc32cd`/`__crc32cb`）<br>4) 便携 `slicing-by-8`（`CRC32C_TABLES`） | Castagnoli 多项式 `0x82F6_3B78`（`CRC32C_POLY_REFL`）；3 路 `STREAM_BLOCK_BYTES = 256` B 独立 `_mm_crc32_u64` 链，每 `ROUND_BYTES = 768` B 经 `_mm_clmulepi64_si128`（`K_2BLOCK`/`K_1BLOCK`）无进位折叠 | [`fg-native/src/checksum.rs`](../crates/fg-native/src/checksum.rs)、TAXC v2、WAL、`worktree.txw` |
| **`cmp`**<br>`common_prefix_len_simd`、`common_suffix_len_simd` | [`compare.rs`](../crates/fg-core/src/simd/compare.rs)<br>[`compare_intel.rs`](../crates/fg-core/src/simd/compare_intel.rs) | 1) x86 `avx2`（`limit >= 32`）<br>2) x86 `sse2`（`limit >= 16`）<br>3) 8B `u64` SWAR（`common_prefix_swar` / `common_suffix_swar`） | 32B `_mm256_cmpeq_epi8` + `_mm256_movemask_epi8` 配合 `trailing_zeros`（前缀）与 `leading_zeros`（后缀）精确定位首个失配字节 | [`line_table.rs`](../crates/fg-algorithms/src/diff/line_table.rs)、[`fossil_matcher.rs`](../crates/fg-algorithms/src/pack/fossil_matcher.rs) |
| **`text`**<br>`scan_text_stats_simd`、`find_newlines_into`、`contains_zero_byte_simd` | [`text.rs`](../crates/fg-core/src/simd/text.rs)<br>[`text_intel.rs`](../crates/fg-core/src/simd/text_intel.rs)<br>[`text_scan_intel.rs`](../crates/fg-core/src/simd/text_scan_intel.rs) | 1) x86 `avx2`（`len >= 32`）<br>2) x86 `sse2`（`len >= 16`）<br>3) 标量/SWAR（`contains_zero_swar`） | AVX2 普查利用双 `pshufb`（`lut_lo`/`lut_hi`）+ `_mm256_min_epu8` 精准识别 Git `convert.c` 例外控制符（`0x08`/`0x09`/`0x0a`/`0x0c`/`0x0d`/`0x1b`）与 `0x7f`，跨块传递 `ends_with_cr`；`find_newlines_into` 偏移钳位至 `u32::MAX` | [`streaming_hash_stats.rs`](../crates/fg-core/src/models/streaming_hash_stats.rs)、[`line_table.rs`](../crates/fg-algorithms/src/diff/line_table.rs) |
| **`teddy`**<br>`TeddyPrefilter` | [`teddy.rs`](../crates/fg-core/src/simd/teddy.rs) | 1) x86 `avx2`（`remaining >= 33`）<br>2) x86 `ssse3`（`remaining >= 17`）<br>3) 标量查表 `find_candidate_scalar` | 2 字节 8 桶（`idx & 7`）高低半字节位掩码 `lo0/hi0/lo1/hi1: [u8; 16]`；32B `_mm256_broadcastsi128_si256` + `_mm256_shuffle_epi8` 与错位载荷 `pos` / `pos + 1` 并行求交，零假阴性返回首个 `(offset, bucket_mask)` | [`secrets.rs`](../crates/fg-gate/src/audit_engine/hygiene_expert/secrets.rs) |

### 1.1 流式文本普查、Teddy 多模式预过滤与 4 路直方图熵

1. **Git `convert.c` 逐字节等价普查**（[`crates/fg-core/src/models/streaming_hash_stats.rs`](../crates/fg-core/src/models/streaming_hash_stats.rs)）：
   - `StreamTextStats::feed` 将每个 64 KiB 块与 `prev_ended_cr` 交由 `scan_text_stats_simd` 返回 `SimdTextChunkStats`；
   - 按 `resolved_cr = (prev_ended_cr + chunk_stats.cr) - ends_with_cr` 与 `lone_cr += resolved_cr - chunk_stats.crlf` 精确累计跨块 `\r\n` 与孤立 `\r`；
   - `finish()` 对末尾悬挂 `\r` 与 DOS EOF（`0x1a`）执行与 Git 一致的扣减，使 `looks_binary()` 与 `convert_is_binary` 逐字节等价。
2. **8 桶零交叉误报 Teddy 密钥预过滤**（[`crates/fg-gate/src/audit_engine/hygiene_expert/secrets.rs`](../crates/fg-gate/src/audit_engine/hygiene_expert/secrets.rs)）：
   - `secret_teddy()` 通过 `OnceLock<Option<TeddyPrefilter>>` 编译静态 `TEDDY_PREFIXES`（10 个去重 2 字节前缀覆盖 16 个 `AC_MARKERS`）：
     - 桶 `0`：`AK`、`AI`（共享 `b0 = 'A'` 与 `b1` 高半字节 `0x4`，零半字节交叉误报）；
     - 桶 `1`：`gh`、`gi`（共享 `b0 = 'g'` 与 `b1` 高半字节 `0x6`，零半字节交叉误报）；
     - 桶 `2..7`：`sk`、`rk`、`xo`、`ey`、`--`、`AS`（全部单元素独占分桶）。
   - `scan_content_secrets` 仅维护单调前进的候选偏移 `next_cand`：当且仅当 `cand_pos < line_end` 时才置 `may_have_ac = true` 并执行 `AcMatcher::has_any_substring`；干净源码行直接跳过 Aho-Corasick DFA，仅对含 `=`/`:` 且右侧存在 `>= MIN_ENTROPY_LITERAL_LEN (20)` 引号字面量的高危赋值行运行熵阈值检查（`ENTROPY_THRESHOLD = 4.2`）。
3. **4 路无写后读停顿香农熵**（[`crates/fg-core/src/math.rs`](../crates/fg-core/src/math.rs)）：
   - `compute_shannon_entropy` 对长度 `< 256` 的 ASCII 输入使用单 `[u32; 128]` 栈直方图；
   - 对 `>= 256` 字节的 ASCII 输入经 `bytes.as_chunks::<4>()` 展开 4 路独立直方图 `hist0..hist3: [u32; 128]` 再归并，消除 CPU 同一缓存槽连续递增的 store-to-load 转发停顿；
   - 非 ASCII 输入确定性回退 `BTreeMap<char, u64>`，输出四舍五入至两位小数。

---

## 二、 VSCode 同构多阶段自适应差分引擎（`AdvancedDiffEngine`）与 WASM 契约

[`crates/fg-algorithms/src/diff/advanced.rs`](../crates/fg-algorithms/src/diff/advanced.rs) 与 [`engine.rs`](../crates/fg-algorithms/src/diff/engine.rs) 将文本差分拆解为可独立验证、可预算熔断的五阶段流水线，同时支撑 CLI 终端渲染与浏览器/扩展侧零拷贝消费：

```mermaid
flowchart LR
    In["old_text / new_text"] --> Edge["common_line_edges: 32B SIMD LCP/LCS + 换行对齐裁剪"]
    Edge --> Table["LineTable::from_slice: find_newlines_into + 64-bit FxHash (SoA 16B/行)"]
    Table --> Route{"核心区最大行数 N?"}
    Route -->|"N <= 64"| BP64["bit_parallel_diff (64-bit) + Compaction"]
    Route -->|"65 <= N <= 256"| BP256["bit_parallel_wide_diff (4x u64 256-bit) + Compaction"]
    Route -->|"N > 256"| Histo["imara_diff::Algorithm::Histogram + postprocess_lines"]
    BP64 --> Hunks["build_line_edits -> LineEdit (old_lines, new_lines, old_bytes)"]
    BP256 --> Hunks
    Histo --> Hunks
    Hunks --> Inline["compute_inline_edits: UTF-8 词元切分 + 微间隙合并"]
    Inline --> Move["detect_moved_blocks: 3 行 Shingle 倒排 + 双向 gap 扩展 + inner_edits"]
    Move --> Out["AdvancedDiffResult (可由 verify_offset_edits 逐字节重构校验)"]
```

### 2.1 四级核心算子与结构化契约

| 阶段 | 核心模块与关键符号 | 阈值 / 算法机制 | 正确性与性能保障 |
| :--- | :--- | :--- | :--- |
| **1. SIMD 边沿裁剪与 SoA 建表** | [`line_table.rs`](../crates/fg-algorithms/src/diff/line_table.rs)<br>`common_line_edges`、`LineTable`、`fx_hash_bytes` | 先以 `common_prefix_len_simd` / `common_suffix_len_simd` 跳过相同头尾并向 `\n` 对齐，再单遍 `find_newlines_into` 填充并行数组 `starts: Vec<u32>`、`ends: Vec<u32>`、`hashes: Vec<u64>` | 每行仅占 16 B，无 `&'a str` 生命周期耦合；全相同文件前置零建表开销 |
| **2. 自适应行对齐与 256-Bit 位并行** | [`engine.rs`](../crates/fg-algorithms/src/diff/engine.rs)、[`bit_parallel.rs`](../crates/fg-algorithms/src/diff/bit_parallel.rs)、[`bit_parallel_wide.rs`](../crates/fg-algorithms/src/diff/bit_parallel_wide.rs) | `DiffAlgorithm::Auto` 按 `BIT_PARALLEL_MAX_LINES = 64`、`BIT_PARALLEL_WIDE_MAX_LINES = 256` 三级路由；`bit_parallel_wide` 使用 512 槽开放寻址 `PeqTableWide`、`[u64; 4]` 掩码、`add_256` 进位链与 `lcs_score_wide` POPCNT 回溯，复用 `BitParallelWideState` | 65–256 行典型代码文件免去建图分配；$> 256$ 行切换 Histogram 规避 Myers 最坏 $O(ND)$；保留 `DiffAlgorithm::Myers`（`compute_xdiff_change_flags`） |
| **3. 字节偏移契约与行内子差分** | [`offset_edit.rs`](../crates/fg-algorithms/src/diff/offset_edit.rs)、[`inline_diff.rs`](../crates/fg-algorithms/src/diff/inline_diff.rs)<br>`OffsetEdit`、`LineEdit`、`verify_offset_edits`、`compute_inline_edits` | `tokenize_utf8_spans` 将 ASCII 标识符、水平空白与标点/多字节 UTF-8 字符切分为安全跨度；剥离公共词元前后缀后按 `<= 64` / `<= 256` / `Histogram` 对齐，并以 `MAX_MICRO_GAP_BYTES = 2` 合并相邻微碎片 | `verify_offset_edits` 校验严格单调、`is_char_boundary` 与 `apply_offset_edits` 逐字节重构等于 `new`；超 `max_budget_ops` 时退回整块 `OffsetEdit` 并置 `hit_budget_limit = true` |
| **4. 3 行 Shingle 块搬移检测** | [`moved_blocks.rs`](../crates/fg-algorithms/src/diff/moved_blocks.rs)、[`moved_blocks_expand.rs`](../crates/fg-algorithms/src/diff/moved_blocks_expand.rs)<br>`detect_moved_blocks`、`MovedBlock`、`eval_match` | 对去空白归一化行构建 3 行 `shingle` 倒排索引（单桶上限 `MAX_POSTINGS = 16`），经 `bridge_gap` 跨越最多 `GAP_LIMIT = 4` 行编辑间隙双向扩张；默认 `min_move_lines = 3`、`min_move_similarity_bps = 8000`、`MIN_MATCHED_BYTES = 40`、`max_budget_ops = 50_000` | 贪心按 `(matched_lines, similarity_bps)` 降序去重互不重叠块，并为其再计算 `inner_edits`；预算耗尽立即停止并返回已发现结果 |

### 2.2 字节偏移数据结构与 `AdvancedDiffOptions` 预算契约

[`offset_edit.rs`](../crates/fg-algorithms/src/diff/offset_edit.rs) 面向 IDE、WASM 与 CLI 统一暴露可序列化（`Serialize`/`Deserialize`）的零歧义字节偏移契约：

- **`OffsetEdit`**：`{ old_start: u32, old_end: u32, new_start: u32, new_end: u32 }`，表达将旧缓冲 `[old_start..old_end)` 替换为新缓冲 `[new_start..new_end)`；超出 `u32::MAX` 字节的输入在 `AdvancedDiffEngine::diff` 入口立即安全返回 `hit_budget_limit = true`。
- **`LineEdit`**：绑定 0-based 半开行区间 `old_lines: LineRange` / `new_lines: LineRange`、整块字节跨度 `old_bytes: OffsetEdit` 及可选行内词级子编辑 `inline_edits: Vec<OffsetEdit>`。
- **`MovedBlock`**：记录搬移源/目标行区间 `old_lines` / `new_lines`、万分比相似度 `similarity_bps: u16`（`0..=10_000`）与搬移块内部的字节级修改列表 `inner_edits: Vec<OffsetEdit>`。
- **`AdvancedDiffOptions` 默认参数与预算护栏**：
  - `compute_inline_edits = true`、`detect_moves = true`；
  - `min_move_lines = 3`、`min_move_similarity_bps = 8000`（`80.00%`）；
  - `max_budget_ops = 50_000`（同时约束行内子差分词元总量与搬移搜索步数，触顶时设置 `AdvancedDiffResult::hit_budget_limit = true` 并保留已产出编辑）。

### 2.3 零依赖 `wasm` 特性与 CLI 高级渲染模式

1. **可选 `wasm` 特性（原生构建零膨胀）**：
   - [`crates/fg-algorithms/Cargo.toml`](../crates/fg-algorithms/Cargo.toml) 声明 `[features] wasm = []`（零额外依赖），仅在开启时编译 [`crates/fg-algorithms/src/diff/wasm_api.rs`](../crates/fg-algorithms/src/diff/wasm_api.rs)；
   - `diff_packed_offsets(old_text, new_text) -> Vec<u32>` 调用 `flatten_line_edits_to_offsets` 并按 `[old_start, old_end, new_start, new_end]` 四元组线性打包，适配 WASM 线性内存零拷贝传输；
   - `diff_to_json(old_text, new_text) -> String` 经 `core::fmt::Write` 直接拼接紧凑 JSON（无 `serde_json` 依赖）；原生双轨发行构建不启用 `wasm`，体积增量为 **0 字节**。
2. **CLI 高级差分渲染**（[`src/bin/taxis_cmd/diff.rs`](../src/bin/taxis_cmd/diff.rs)、[`diff_render.rs`](../src/bin/taxis_cmd/diff_render.rs)、[`diff_advanced_render.rs`](../src/bin/taxis_cmd/diff_advanced_render.rs)）：
   - `DiffRenderMode` 新增以下可独立或组合启用的输出选项：

| CLI 标志 | `DiffRenderMode` 字段 | 渲染行为与格式输出 |
| :--- | :--- | :--- |
| **`--detect-moves`** | `detect_moves: bool` | 对文本文件运行 `detect_moved_blocks`，在标准统一补丁前输出 `~ MOVE L<os>-L<oe> -> L<ns>-L<ne> (sim=<p>%, <k> inline edits)` 及搬移内部行内变更；与 `--word-diff` 联用或在 `--format agent-compact` 下从普通增删 hunk 中剔除纯搬移行 |
| **`--word-diff`** | `word_diff: bool` | 按 hunk 输出 `[-old-]{+new+}` 词元/字符级行内差分，退化块保持整行标记 |
| **`--format agent-compact`**<br>（或 `--format=agent-compact`） | `agent_compact: bool` | 自动启用 `detect_moves` 与 `compute_inline_edits`，折叠为 `=== <path> (+A/-D, moves=M) ===` 与 `@L<n>: [-old-]{+new+}`，压缩 AI Agent 上下文 token 消耗 |

---

## 三、 Data-Oriented Design (DOD) 零拷贝索引、Morsel 并行池与热路径消分配

### 3.1 `FlatIndxView<'a>` 零反序列化视图与 `ls-files` 流式快路径

[`crates/fg-native/src/sections/indx_flat.rs`](../crates/fg-native/src/sections/indx_flat.rs) 针对全量路径枚举与点查场景消除 `StagingIndex` / `Vec<IndexEntry>` 的每条目 `String` 堆分配：

- **4 字节偏移索引表**：`FlatIndxView::parse(raw: &'a [u8])` 在单遍线性校验中验证 `declared <= MAX_RECORD_COUNT`、每条记录的 `path_len <= MAX_FIELD_LEN`、UTF-8 合法性与无内嵌 NUL、有效 `FileMode`/`IndexStage`/标志位以及 `(path, stage)` 严格升序，仅将每条记录起始字节偏移存入 `offsets: Vec<u32>`（每条目仅 4 B）；
- **零分配查询与迭代 API**：
  - `get(index: usize) -> Option<FlatIndxEntryRef<'a>>`：$O(1)$ 解码借用条目（含 `path: &'a str`、`oid: &'a [u8; 20]`、`mode`、`stage`、`flags`、`stat: StatCache`）；
  - `find_by_path(target_path: &str, target_stage: IndexStage) -> Option<FlatIndxEntryRef<'a>>`：基于 `decode_key_at` 执行 $O(\log N)$ 零堆分配二分检索；
  - `iter(&self) -> FlatIndxIter<'_>`：实现 `ExactSizeIterator` 的升序零分配迭代器；
  - `FlatIndxEntryRef` 常量位掩码判定方法：`is_assume_valid()`、`is_skip_worktree()`、`is_intent_to_add()`；
- **CLI 接入**（[`src/bin/taxis_cmd/list_files.rs`](../src/bin/taxis_cmd/list_files.rs)）：在非 JSON 仅显示缓存模式（`is_cached_only_text_mode`）且主工作树存在 `.taxis/repo.txc` 时，`try_stream_primary_flat_indx` 直接解析 `SectionTag::Indx` 并经 `stream_flat_indx_to_writer` 借助 40 B 栈缓冲 `encode_hex_40` 流式写入 64 KiB `BufWriter`（遇到 `BrokenPipe` 优雅退出）。

### 3.2 DuckDB 风格无锁 `morsel_pool` 与全链路消分配

1. **无锁原子游标 `morsel_pool`**（[`crates/fg-pools/src/morsel_pool.rs`](../crates/fg-pools/src/morsel_pool.rs)）：
   - 暴露 `try_run_morsel_parallel`、`run_morsel_parallel` 与 `map_morsel_parallel`（默认 `DEFAULT_MORSEL_SIZE = 64`、`DEFAULT_MAX_WORKERS = 8`）；
   - `resolve_dispatch_shape` 将工作线程数钳位至 `max_workers.clamp(1, available_parallelism).min(morsel_count).max(1)`；当 `workers <= 1` 时零线程派生直接执行 `run_sequential`；
   - 多线程路径仅共享单一 `AtomicUsize` 游标，各工作线程通过 `cursor.fetch_add(1, Ordering::Relaxed)` 无锁认领 `[start..end)` 分片，彻底消除热路径 `Mutex` 争用；结果由 `flatten_ordered_chunks` 按 `start` 排序还原精确输入顺序，并通过 `std::thread::scope` + `catch_unwind` 确保异常不泄露且可被安全捕获或传播。
2. **高频编解码与分块引擎消分配打磨**：
   - **栈 `[u8; 10]` Git 双射变长整数**（[`crates/fg-core/src/math.rs`](../crates/fg-core/src/math.rs)）：`encode_git_offset_varint(u64) -> ([u8; 10], usize)` 以 `const fn` 在栈缓冲中逆序写入并返回 `(buf, start_index)`，`decode_git_offset_varint(&[u8]) -> Option<(u64, usize)>` 则前向解码并返回 `Option<(decoded_value, bytes_consumed)>`，消除 `OFS_DELTA` 与 `DIRC` v4 路径前缀压缩循环内的堆搬移；
   - **4 路展开 Gear FastCDC**（[`crates/fg-algorithms/src/cdc/fast_cdc.rs`](../crates/fg-algorithms/src/cdc/fast_cdc.rs)）：`FastCdcChunker::next_boundary` 调用 `scan_gear_window` 在 `mask_s`/`mask_l` 双归一化窗口内每次展开 4 字节评估指纹并停在最早满足 `(fp & mask) == 0` 的字节位置，配合 `FastCdcIter` 与 `FastCdcBoundaryIter` 零分配流式输出；
   - **可复用 Landmark 索引与 SIMD 扩展的 Fossil Delta**（[`crates/fg-algorithms/src/pack/fossil_matcher.rs`](../crates/fg-algorithms/src/pack/fossil_matcher.rs)）：`FossilBaseIndex` 在包窗口内跨目标复用 `landmark_table`/`collision_chain`，`find_best_landmark_match` 调用 `common_suffix_len_simd` 与 `common_prefix_len_simd` 沿匹配锚点执行 SIMD 双向扩展；
   - **16 阶段生命周期钩子直连**（[`src/bin/taxis_cmd/pipeline_hooks.rs`](../src/bin/taxis_cmd/pipeline_hooks.rs)、[`unarchive.rs`](../src/bin/taxis_cmd/unarchive.rs)）：统一由 `dispatch_lifecycle_phase`、`assert_pipeline_context_approved_with_repo` 与 `assert_pipeline_approved(UnarchiveHookInput)` 直连全部 16 个 `HookPhase` 及解档入库前全量 `PreCommit` + `PreExchange` 审计（移除多余转发包装层）。

---

## 四、 搬移感知 5D ELOC 守恒折扣与三方文本合并图嫁接

### 4.1 搬移守恒 5D ELOC（`eloc_5d_moves.rs`）

[`crates/fg-algorithms/src/diff/eloc_5d.rs`](../crates/fg-algorithms/src/diff/eloc_5d.rs) 与 [`eloc_5d_moves.rs`](../crates/fg-algorithms/src/diff/eloc_5d_moves.rs) 将代码搬移从“删除 + 重写双倍计费”修正为有界守恒模型（`FGT-ALG-001`）：

- **严格门控条件**：仅当 `physical_lines_added >= MOVE_GATE_MIN_LINES (5)` 且 `physical_lines_deleted >= MOVE_GATE_MIN_LINES (5)` 时，才调用 `AdvancedDiffEngine::diff`（配置 `min_move_lines = 5`、`min_move_similarity_bps = 9_000` 即 90.00%）；
- **未触及行精确折减**：遍历检出的每个 `MovedBlock`，统计块内同时满足 `LineSemanticKind::Substantive` 且**未被 `block.inner_edits` 触及**（`!is_old_line_touched` / `!is_new_line_touched`，对空跨度零长度插入亦精确校验行内或行尾无换行插入边界）的纯搬移有效代码行，取双边配对最小值 `conserved = block_del.min(block_add)`，以 `discount_factor = 1.0 - MOVE_CONSERVATION_WEIGHT`（`MOVE_CONSERVATION_WEIGHT = 0.15`，即保留 15% 搬移成本、减免 85% 重复计费）扣减 `effective_lines_added` 与 `effective_lines_deleted`；
- **防刷量语义隔离**：搬移块内被 `inner_edits` 改写的行维持 `1.0x` 全额计费；同时先在完整文件上下文运行注释状态机（`classify_file_lines_into`），将 `/* ... */` 块注释内代码取消注释并移至新位置时因旧侧语义非 `Substantive` 而获得 0 搬移折扣。

### 4.2 搬移感知三方文本合并（`text_merge_moves.rs`）

[`crates/fg-algorithms/src/merge/text_merge.rs`](../crates/fg-algorithms/src/merge/text_merge.rs) 与 [`text_merge_moves.rs`](../crates/fg-algorithms/src/merge/text_merge_moves.rs) 在标准 `xdl_merge` 簇冲突之上增加单层安全的搬移图嫁接（Move Grafting）：

1. **删除搬移识别（`deleted_mover`）**：当基线同一簇跨度 `>= MIN_LINES (5)` 行且双方均有编辑时，重构双方输出；若恰好一方将整簇删空而另一方保留并做了局部修改，则标定删空方为搬移候选者；
2. **无歧义唯一目标验证（`unique_block` + `find_dest`）**：对搬移方执行 `AdvancedDiffEngine::diff`（`min_move_lines = 5`、`min_move_similarity_bps = 9_000`、`compute_inline_edits = false`），要求未触发预算上限（`!hit_budget_limit`）、基线簇内仅匹配**唯一**高相似搬移块且对侧全部编辑均严格落入该块内部，并在目标位置所在簇确认：`ce.len() == 1`、无对侧叠加编辑、未被其他嫁接认领（`!claimed[idx]`）且目标邻接/其他编辑簇不存在重复块（`!has_dup`）；
3. **单层防递归干净合入（`try_graft`）**：基于基线块、搬移后新块与编辑方重构块，以 `allow_move_graft = false` 调用 `TextThreeWayMerge::merge_utf8_inner`；仅当三方合并 `is_clean == true` 时清空原删除簇并将合入结果精确插回目标插入簇前缀/后缀之间；任何歧义、多匹配或内部冲突均 Fail-Closed 退回标准 `<<<<<<<` / `=======` / `>>>>>>>` 冲突块。

---

## 五、 `taxis bench --simd` 实测基线与双轨发行产物体积

通过 `taxis bench --simd`（[`src/bin/taxis_cmd/bench_simd.rs`](../src/bin/taxis_cmd/bench_simd.rs)，夹具位于 [`bench_simd_fixtures.rs`](../src/bin/taxis_cmd/bench_simd_fixtures.rs)）可在运行期打印 `CpuCapsJson` 与 8 项微基准耗时及吞吐量：

- **调用口径**：支持标准表格输出（`taxis bench --simd`）与结构化 JSON 输出（`taxis bench --simd --json`），每项预热 8 轮后使用 `std::hint::black_box` 防止编译器死代码消除；
- **实测宿主环境**：`sse2=true ssse3=true sse4.2=true pclmulqdq=true avx2=true neon=false`（`release` 构建）：

| 基准项（`taxis bench --simd`） | 迭代次数 | 单次耗时 | 实测吞吐量 | 测量负载与验证结果 |
| :--- | :---: | :---: | :---: | :--- |
| **`crc32c_64k_simd`** | `2048` | `2.43 us/op` | `26.92 GB/s` | `65,536 B` 载荷（3 路 PCLMULQDQ + SSE4.2 折叠） |
| **`text_stats_64k_simd`** | `1024` | `3.97 us/op` | `16.49 GB/s` | `65,536 B` Rust 文本 AVX2 全字类统计 |
| **`common_prefix_64k_simd`** | `2048` | `1.39 us/op` | `47.07 GB/s` | `65,536 B` 缓冲 `matched_prefix=65535` AVX2 32B 比对 |
| **`diff_10k_lines_single_edit`** | `64` | `19.58 us/op` | `-` | `10,000` 行单处修改（SIMD 公共边剪枝 + 按需行表，`lines=10000, hunks=1`） |
| **`diff_256_lines_bit_parallel_wide`** | `1024` | `3.41 us/op` | `-` | `256` 行 4 字位并行对齐（`lines=256`） |
| **`diff_moved_150_lines_agent_compact`** | `64` | `50.76 us/op` | `-` | `150` 行含搬移与行内修改（`moved_blocks=1, inner_edits=1`） |
| **`secrets_scan_clean_1mb_teddy`** | `32` | `1.06 ms/op` | `991.02 MB/s` | `1 MiB` 干净 Rust 文本全量密钥扫描（`findings=0`） |
| **`flat_indx_5k_zero_copy`** | `256` | `740.26 us/op` | `-` | `5,000` 条 `INDX` 负载（`550 KB`）零拷贝校验 + 全量迭代 |

### 双轨发行产物与特征体积实测（`scripts/ps1/build-dist.ps1 -Variant all`）

在 `release-compact` 配置下验证双轨打包与发布卫生门禁（`profile=release`、`bench=false`、零基准/测试符号残留）：

- **`taxis-ast.exe`**（`--no-default-features --features dist-ast`）：**`7.17 MiB`**（`7,519,744 bytes`）
- **`taxis-slim.exe`**（`--no-default-features --features dist-slim`）：**`6.30 MiB`**（`6,608,384 bytes`）
- **可选 `fg-algorithms/wasm` 特性**：由于由 `[features] wasm = []` 严格隔离且未接入根 crate 特性图，对原生双轨发行产物体积贡献为 **`0 bytes`**。

### 5.1 本次落地新增与关键测试守卫清单

- **SIMD 与 DOD 原语自测**：`crates/fg-core/src/simd/{checksum_tests.rs,compare_tests.rs,text_tests.rs,teddy_tests.rs}` 与 `crates/fg-core/src/math.rs`（验证 AVX2/SSE4.2/PCLMULQDQ/SSSE3/SWAR 逐字节及全余数长度一致）；`crates/fg-pools/src/morsel_pool_tests.rs` 与 `crates/fg-native/src/sections/indx_flat_tests.rs`。
- **多阶段差分、搬移守恒与合并嫁接测试**：`crates/fg-algorithms/src/diff/{bit_parallel_wide_tests.rs,moved_blocks_tests.rs,advanced_tests.rs,eloc_5d_moves.rs,wasm_api.rs}` 与 `crates/fg-algorithms/src/merge/text_merge.rs`（验证搬移 15% 守恒、取消注释零折扣、单层图嫁接与字节重构等价）。
- **CLI 与安全扫描集成**：`src/bin/taxis_cmd/{diff_render.rs,list_files.rs}`、`crates/fg-gate/src/audit_engine/hygiene_expert/secrets_tests.rs` 与 `tests/rust/test_simd_and_advanced_diff.rs`（验证 Teddy 预过滤零假阴性、CLI 搬移/词级渲染与端到端一致性）。

---

## 六、 M1–M3 前沿 Rust 内核演进架构

围绕 Framekernel TCB 收敛、数据导向（DOD）索引布局、增量存储日志与原生 SIMD/异步/增量计算原语，内核完成三阶段演进：

1. **Framekernel Unsafe TCB 收敛与验证矩阵（M1）**：
   - 将 AVX2 256-bit 位并行 Myers 步进内核与整列循环 `run_columns_256_simd` 上收至 [`crates/fg-core/src/simd/bit_parallel.rs`](../crates/fg-core/src/simd/bit_parallel.rs)，使 `fg-object`、`fg-pools`、`fg-algorithms`、`fg-topology`、`fg-transport`、`fg-gate` 6 个纯净 crate 执行 `#![forbid(unsafe_code)]`；`fg-core`、`fg-index`、`fg-native`、`fg-storage` 执行 `#![deny(unsafe_code)]` + 受控 TCB 子模块豁免，由 `taxis audit kernel --boundary` 强制守卫。
   - 引入 `fg-core::simd::token` 能力令牌调度、SIMD UTF-8/NUL 校验（`utf8.rs`）、SIMD Hex 编解码（`hex.rs`）、AArch64 NEON 算子与 AVX-512 探测；完成 [`crates/fg-index/src/dense_index.rs`](../crates/fg-index/src/dense_index.rs) `GermanPathView`（16 B）+ `DenseIndexColumns` SoA + `ConflictSparseSet` 零分配索引重构，并补齐 [`crates/fg-storage/tests/dst_crash_recovery.rs`](../crates/fg-storage/tests/dst_crash_recovery.rs)、[`crates/fg-pools/tests/loom_morsel_and_sieve.rs`](../crates/fg-pools/tests/loom_morsel_and_sieve.rs) 与 [`tests/rust/proptest_kernel_invariants.rs`](../tests/rust/proptest_kernel_invariants.rs)。
2. **TAXD 增量热日志、Sapling `IdDag` 与简洁静态索引（M2）**：
   - 新增 [`crates/fg-native/src/delta_log.rs`](../crates/fg-native/src/delta_log.rs)（TAXD v1）：绑定 `base_txc_crc` 的追加式热区帧日志 `.txd`，支持残尾（torn tail）就地 `set_len` 截断修复与超过 64 帧 / 256 KiB 自动折叠回 `repo.txc`，并在 `NativeRefCacheStamp` 同步校验 `.txd` 尾部签名。
   - 新增 [`crates/fg-algorithms/src/query/id_dag.rs`](../crates/fg-algorithms/src/query/id_dag.rs)、[`bp128.rs`](../crates/fg-algorithms/src/bp128.rs) 与 [`crates/fg-storage/src/id_dag_store.rs`](../crates/fg-storage/src/id_dag_store.rs)（`taxis-iddag.txg` 持久化分段拓扑 DAG + BP128 块位压缩，接入 `RevsetGraph::persistent_id_dag()` 快速路径）。
   - 新增 [`crates/fg-algorithms/src/succinct_mphf.rs`](../crates/fg-algorithms/src/succinct_mphf.rs) 与 [`crates/fg-storage/src/backends/idx_mphf.rs`](../crates/fg-storage/src/backends/idx_mphf.rs)（`.txmph` `PtrHashMphf` $O(1)$ 免二分检索）、[`succinct_rank9.rs`](../crates/fg-algorithms/src/succinct_rank9.rs)（`Rank9BitVector` + 分块 `PartitionedEliasFano`），以及 [`reflink.rs`](../crates/fg-storage/src/reflink.rs) macOS `clonefile(2)` CoW 支持。
3. **纯 Rust SIMD BLAKE3、完成队列 I/O 与 Salsa 增量依赖图（M3）**：
   - 新增 [`crates/fg-core/src/simd/blake3_simd.rs`](../crates/fg-core/src/simd/blake3_simd.rs)（8 路 AVX2 / 4 路 SSE2 / NEON / scalar）、[`crates/fg-core/src/crypto/blake3.rs`](../crates/fg-core/src/crypto/blake3.rs)（通过官方 0..102,400 B 测试向量逐字节校验）与全工作区 `HashAlgorithm::Blake3` 支持（保持 Git SHA-1/SHA-256 协议边界严格隔离）。
   - 新增 [`crates/fg-storage/src/batch_io/mod.rs`](../crates/fg-storage/src/batch_io/mod.rs)（Windows Win32 IOCP `GetQueuedCompletionStatusEx` 并发批量异步读 / Linux `io_uring` 探测 / `morsel_pool` 安全回退）并接入 [`PackWindowReader::read_ranges_batch`](../crates/fg-storage/src/backends/pack_window.rs)。
   - 新增 [`crates/fg-topology/src/incremental_graph.rs`](../crates/fg-topology/src/incremental_graph.rs)（Salsa 风格 `Revision` + Early Cutoff + 有界 `MAX_CACHED_NODES = 16,384`）并集成至 [`src/bin/taxis_cmd/daemon_runtime.rs`](../src/bin/taxis_cmd/daemon_runtime.rs)。

### 6.1 `--extended` M1–M3 扩展微基准实测（`taxis bench --simd --extended`）

| 扩展基准项 | 迭代次数 | 单次耗时 | 实测吞吐量 | 测量说明 |
| :--- | :---: | :---: | :---: | :--- |
| **`utf8_no_nul_64k_simd`** | `2048` | `1.43 us/op` | `44.44 GB/s` | `63,600 B` SIMD UTF-8 + NUL 联合扫描 |
| **`hex_encode_40_simd`** | `16384` | `0.01 us/op` | `2.98 GB/s` | 20 B 摘要编码为 40 B hex |
| **`dense_index_10k_build_lookup`** | `16` | `6.65 ms/op` | `-` | 构建 10,000 条目 DOD SoA 索引并检索 500 次 |
| **`taxd_hot_ref_append`** | `32` | `1.19 ms/op` | `-` | `repo.txc` 零重写条件下的 `.txd` 增量热更新 |
| **`id_dag_ancestors_100k`** | `2048` | `0.04 us/op` | `-` | 100,000 提交线性段 DAG `ancestors()` 全集求值 |
| **`mphf_lookup_100k`** | `32` | `469.25 us/op` | `1.70 GB/s` | `PtrHashMphf` 批量 100,000 键 $O(1)$ 槽位解析 |
| **`blake3_64k_simd`** | `512` | `42.08 us/op` | `1.56 GB/s` | `65,536 B` 纯 Rust AVX2 8 路 BLAKE3-256 计算 |
