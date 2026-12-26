# 05. 核心算法算子与数据结构实现说明

> **所属模块**：`fractal-git/docs/`
> **核心议题**：如实说明 `fg-algorithms`、`fg-core` 与 `fg-topology` 中**已落地算法算子**的数学模型、复杂度边界与实测基线，剥离夸大表述并明确未实现方向。

---

## 一、 偏序集（Poset）与校正提交日期（CCD v2）

在提交 DAG 中，祖先可达性判定（`is_ancestor(u, v)`）常用于合并基查询与快进检查。

### 1. 校正提交日期（Corrected Commit Date, CCD v2）定义
为每个提交节点 $v \in V$ 关联提交时间戳 $\tau(v) \in \mathbb{N}$，递推定义单调值 $\Phi(v)$：

$$\Phi(v) = \begin{cases} \tau(v), & \text{if } \text{parents}(v) = \emptyset \\ \max\left(\tau(v), \max_{p \in \text{parents}(v)} \Phi(p) + 1\right), & \text{otherwise} \end{cases}$$

### 2. 复杂度与实测边界
- **负向快速排除（$O(1)$）**：若 $\Phi(u) \ge \Phi(v)$ 且 $u \ne v$，则 $u$ 必然不是 $v$ 的祖先，可立即返回 `false`；
- **正向或未排除分支（非 $O(1)$）**：当 $\Phi(u) < \Phi(v)$ 时，仍需经最大堆优先队列沿父指针执行 DAG 遍历（最坏复杂度 $O(E \log V)$）。
- **实现位置与实测**：[`../crates/fg-core/src/models/generation.rs`](../crates/fg-core/src/models/generation.rs)、[`../crates/fg-algorithms/src/traverse/dag_walk.rs`](../crates/fg-algorithms/src/traverse/dag_walk.rs)。`taxis bench -m 5`（`release`）实测标量负向比较 `corrected_commit_date_cutoff_o1` 为 Linux `1 ns` / Windows `< 1 ns`；深历史最近公共祖先 `dag_walker_merge_base_deep_history` 为 Linux `3.44 µs` / Windows `3.03 µs`。

---

## 二、 补丁可交换性与搬移感知三方文本合并（`ThreeWayMerge` / `TextThreeWayMerge`）

在三方合并 $\text{Merge}(O, A, B)$ 中，当两个分支修改的文件路径集合互不相交（$\text{Paths}(A) \cap \text{Paths}(B) = \emptyset$）时，变更顺序可交换，无需进入行级文本三方合并，只需合并变更条目集合并重建受影响的树节点（复杂度随变动路径数与树深度线性增长，非绝对 $O(1)$）。

当两分支触及同一路径时，进入行级三方文本合并 [`TextThreeWayMerge`](../crates/fg-algorithms/src/merge/text_merge.rs) 与搬移感知嫁接子模块 [`text_merge_moves.rs`](../crates/fg-algorithms/src/merge/text_merge_moves.rs)：
- **搬移感知图嫁接（Move Grafting）**：当同一基线簇（$\ge 5$ 行）出现「一方完整删除并搬移至他处（`AdvancedDiffEngine::diff` 检出唯一搬移块，相似度 $\ge 90\%$）vs 另一方在原位做局部修改」且目标位置无重叠修改或重复片段干扰时，`plan_move_grafts` 以 `allow_move_graft = false` 单层递归合入修改并嫁接至搬移新址；若存在任何歧义或内部冲突，Fail-Closed 回退标准 Git 冲突标记。

---

## 三、 256-Bit 路径 Bloom 过滤器（Kirsch-Mitzenmacher）

在历史日志路径过滤场景中，可为提交附加 256 位（32 字节，4 个 `u64`）路径 Bloom 过滤器，用双基哈希线性组合模拟 $k = 7$ 轮哈希：

$$g_i(x) = h_1(x) + i \cdot h_2(x) \pmod{256}$$

- 假阳性率近似为 $\varepsilon \approx \left(1 - e^{-7n/256}\right)^7$（当单提交触及 $n = 5$ 个路径时理论约 $5.6 \times 10^{-7}$，$n = 15$ 时约 $0.23\%$；当单提交触及大量路径时假阳性率会上升，需回退完整树比对）；
- 实际跳过树解包的比例取决于目标路径在历史中的修改稀疏度。
- **实现位置与实测**：[`../crates/fg-core/src/models/bloom.rs`](../crates/fg-core/src/models/bloom.rs)。`taxis bench -m 5`（`release`）实测 `bloom_filter_path_query` 在 Linux 与 Windows 均为 **`16 ns`**（约 `60M op/s`）。

---

## 四、 序列差分：SIMD 边沿裁剪、256-Bit 多字位并行、Histogram 与搬移/词内多阶段差分

在 [`../crates/fg-algorithms/src/diff/`](../crates/fg-algorithms/src/diff/mod.rs) 中组合了多级文本差分算子，并由 [`AdvancedDiffEngine`](../crates/fg-algorithms/src/diff/advanced.rs) 与 [`DiffEngine`](../crates/fg-algorithms/src/diff/engine.rs) 统一调度：
- **SIMD 边沿裁剪与 SoA `LineTable`（[`line_table.rs`](../crates/fg-algorithms/src/diff/line_table.rs)）**：`common_line_edges` 调用 `fg_core::simd::{common_prefix_len_simd, common_suffix_len_simd}` 跳过相同头尾并对齐 `\n` 边界；`LineTable::from_slice` 经 `find_newlines_into`（32B AVX2 / 16B SSE2）与 64 位 `fx_hash_bytes` 单遍构建紧凑 SoA 索引（`starts`/`ends`/`hashes`，16 B/行）；`old_text == new_text` 短路检查为线性 $O(n)$ 字节比对（非 $O(1)$），可跳过后续差分图构建。
- **三级自适应位并行与 Histogram 路由**：
  - `<= 64` 行（`BIT_PARALLEL_MAX_LINES = 64`）：单字 64 位寄存器 Myers/LCS（[`bit_parallel.rs`](../crates/fg-algorithms/src/diff/bit_parallel.rs)）+ Git `Compaction`；
  - `65..=256` 行（`BIT_PARALLEL_WIDE_MAX_LINES = 256`）：4 字 256 位多字位并行 Myers（[`bit_parallel_wide.rs`](../crates/fg-algorithms/src/diff/bit_parallel_wide.rs)，512 槽开放寻址 `PeqTableWide` + `add_256` 跨字进位链 + `lcs_score_wide` POPCNT 回溯）+ `Compaction`；
  - `> 256` 行（或显式 `DiffAlgorithm::Histogram`）：自动切换 `imara_diff::Algorithm::Histogram`（避免 Myers 最坏 $O(ND)$ 退化）；保留 `DiffAlgorithm::Myers`（`compute_xdiff_change_flags`）。
- **词内子差分、3 行 Shingle 搬移检测与搬移守恒 5D ELOC**：[`inline_diff.rs`](../crates/fg-algorithms/src/diff/inline_diff.rs) 对修改块执行 UTF-8 安全词元切分与微间隙合并（`MAX_MICRO_GAP_BYTES = 2`）；[`moved_blocks.rs`](../crates/fg-algorithms/src/diff/moved_blocks.rs) 与 [`moved_blocks_expand.rs`](../crates/fg-algorithms/src/diff/moved_blocks_expand.rs) 基于 3 行 shingle 倒排索引与双向 gap 桥接（`GAP_LIMIT = 4`）识别块搬移及 `inner_edits`（可由 `verify_offset_edits` 逐字节无损重构校验）；[`eloc_5d_moves.rs`](../crates/fg-algorithms/src/diff/eloc_5d_moves.rs) 对 $\ge 5$ 行、$\ge 90\%$ 相似度的纯搬移未改写代码行按 `MOVE_CONSERVATION_WEIGHT = 0.15` 折减有效行数。
- **实测（`taxis bench -m 5`, `release` 历史基线 & `taxis bench --simd`, `release`）**：
  - `bit_parallel_myers_64_lines`：Linux `239 ns` / Windows `248 ns`
  - `myers_diff_swar_tokens`：Linux `1.28 µs` / Windows `1.73 µs`
  - `canonical_tree_diff_streaming`：Linux `739 ns` / Windows `814 ns`
  - `diff_256_lines_bit_parallel_wide`：`3.38 us/op`（256 行）；`diff_10k_lines_single_edit`：`51.32 us/op`（10,000 行 1 hunk）；`diff_moved_150_lines_agent_compact`：`50.55 us/op`（`moved_blocks=1, inner_edits=1`）

---

## 五、 Elias-Fano 单调递增整数压缩

对于单调递增整数序列 $0 \le s_0 \le s_1 \le \dots \le s_{n-1} \le U$，Elias-Fano 将低 $l = \lfloor \log_2(U/n) \rfloor$ 位定长拼接、高位用一元码编码，总比特数上界约为 $n(2 + \lceil \log_2(U/n) \rceil)$。

- **当前实现边界**（[`../crates/fg-algorithms/src/succinct.rs`](../crates/fg-algorithms/src/succinct.rs)）：低位访问为 $O(1)$，高位 `select_high_1` 目前采用 64 位词级采样扫描，在极大序列下会退化为 $O(N/64)$；基于 `select9`/`darray` 的严格 $O(1)$ 选择表属于后续优化提案（见 [`ALGORITHMIC_OPTIMIZATION_SURVEY.md`](ALGORITHMIC_OPTIMIZATION_SURVEY.md)）。
- **实测（`taxis bench -m 5`, `release`）**：`elias_fano_random_access_32k` 在 Linux 与 Windows 均为 **`8 ns`**。

---

## 六、 SpacePlan 离散事件磁盘水位仿真

在受限磁盘下执行原位解压或分片重打包时，可用空间随解压写入与批量截断动态波动：

$$F_i = F_{i-1} - E_i + \begin{cases} P_{i-1} + T_i, & \text{if } P_{i-1} + T_i \ge W \lor i = N \\ 0, & \text{otherwise} \end{cases}$$

- 最低水位 $F_{\text{trough}} = \min_{1 \le i \le N} F_i$ 必须满足 $F_{\text{trough}} \ge H_{\text{safe}}$（默认 `DEFAULT_SAFETY_HEADROOM_BYTES = 100 MiB`），否则在触碰磁盘前返回 `FractalError::InsufficientDiskSpace`。
- [`../crates/fg-algorithms/src/space_plan/mod.rs`](../crates/fg-algorithms/src/space_plan/mod.rs) 全程使用 `i128` 算术，避免减法下溢 panic。

---

## 七、 贝叶斯共轭信用、线性里程碑归约与 5D 欧氏指标

### 1. Jeffreys $\text{Beta}(0.5, 0.5)$ 后验（`crates/fg-gate/src/credit.rs`）
给定 $k$ 次通过与 $n - k$ 次失败：

$$\mathbb{E}[\theta] = \frac{k + 0.5}{n + 1.0}, \quad \text{Var}(\theta) = \frac{(k + 0.5)(n - k + 0.5)}{(n + 1.0)^2 (n + 2.0)}$$

- $n = 0$ 时均值 $0.5$ 仅表示无信息先验，不可当作实测及格；随样本量 $n$ 增大，后验方差以 $O(1/n)$ 收敛。

### 2. 分层历史归约与 5D 偏离度（澄清事实）
> **概念澄清**：早期文案曾将归约与流形模块描述为“K-Means 聚类提取凸包极值”、“全息演化张量”与“可逆重构”。以下为当前代码的真实实现：

- **线性里程碑归约（[`../crates/fg-topology/src/history_rollup.rs`](../crates/fg-topology/src/history_rollup.rs)）**：`HierarchicalHistoryRollup::rollup_records` 对一组 `AuditRecord` 做**确定性线性聚合**——累加净质量增量 `net`、瞬态分配数 `alloc`、违规数 `viol`、恒真断言数 `taut`，继承首条 `prev` 指纹与末条 `rev` 指纹，并重签为 1 条 `< 350B` 紧凑里程碑记录。该过程是**有损汇总**（无法从单条里程碑反向还原被折叠的逐条原始记录），且不执行 K-Means 聚类或凸包计算。由于紧凑记录缺少样本分母，汇总结果中实测试验数为 0 并省略 `mut_kill`。
- **5D 相空间偏离度（[`../crates/fg-topology/src/manifold.rs`](../crates/fg-topology/src/manifold.rs)）**：`Riemann5DPhaseVector::distance_from_origin` 计算的是以 `(0, 0, 1, 0, 0)` 为原点的标准 **5 维欧氏距离**：
  $$d = \sqrt{d_{\text{line}}^2 + d_{\text{col}}^2 + (d_{\text{reuse}} - 1)^2 + d_{\text{shared}}^2 + d_{\text{payload}}^2}$$
  同时 `TrinityManifoldEvaluator` 在缺少权威试验样本与校准模型时，明确将 `avg_mutant_kill_rate`、`bayesian_credit`、`net_debt_delta` 置为 `None`，绝不以静态默认值回填。

---

## 八、 统一 `CommitGraph` 与 `CcdIndex<S>` 祖先判定及合并基求解

- **`CcdIndex::from_table<S: BuildHasher>`**（[`../crates/fg-algorithms/src/traverse/corrected_date_index.rs`](../crates/fg-algorithms/src/traverse/corrected_date_index.rs)）：支持直接借用基于 `FastOidHasher` 的 `FastOidMap<(Vec<Oid>, u64)>` 零拷贝构建 `CcdIndex`，消除向默认 `SipHash` 哈希表转换的冗余内存开销；
- **`CommitGraphReader::get_generation_and_parents`**（[`../crates/fg-storage/src/commit_graph.rs`](../crates/fg-storage/src/commit_graph.rs)）：从 `CDAT`（及章鱼合并 `EDGE` 块）零堆分配读取 30 位世代号与 `SmallParentList`，并在 `MAX_COMMIT_GRAPH_GENERATION = 0x3fff_ffff`（饱和哨兵 $2^{30}-1$）与 `0` 处禁用世代剪枝以确保正确性；
- **全链路统一入口**（[`../src/bin/taxis_cmd/commit_walk_ancestry.rs`](../src/bin/taxis_cmd/commit_walk_ancestry.rs)）：`open_commit_graph` 优先读取 `common_dir` 并拒绝 `base_graph_count != 0` 的链式图；`is_ancestor_commit` 与 `find_best_common_ancestors` 分别执行世代剪枝祖先判定与 `CcdIndex::merge_bases`（含浅克隆/部分存储降级），统一服务于 `refs`、`remote_sync_push`、`branch` 与 `repo_view`。

---

## 九、 密集 CSR + `RoaringBitmap` 组合式 Revset 查询引擎

- **扁平 CSR 与不可达符号隔离**（[`../crates/fg-algorithms/src/query/revset_csr.rs`](../crates/fg-algorithms/src/query/revset_csr.rs)、[`../crates/fg-algorithms/src/query/revset_graph.rs`](../crates/fg-algorithms/src/query/revset_graph.rs)）：`collect_csr_data` 以线性两遍计数 + 原地压实编译双向平铺 CSR 数组（`parent_ids` / `child_ids`），将 `all_heads()` + `HEAD` 可达集约束在 `0..reachable_len`，而显式孤立 `Symbol` 置于 `reachable_len..N`，防止污染 `all()`、`heads()`、`roots()`、`merges()` 与 `~x`；
- **`RoaringBitmap` 代数与对称谓词下推**（[`../crates/fg-algorithms/src/query/revset.rs`](../crates/fg-algorithms/src/query/revset.rs)）：基于密集 `u32` 索引执行位图集合代数与迭代 CSR 扩展，并对 `And` / `Diff` 中的 `Files` 与 `Not(Files)` 实施对称谓词下推，将高开销的树差分过滤限定在缩窄后的候选子集上；CLI 侧通过 `RepoRevsetGraph`（[`../src/bin/taxis_cmd/view_cmd/revset_graph.rs`](../src/bin/taxis_cmd/view_cmd/revset_graph.rs)）复用共享 `commit-graph`、单次解码元数据缓存与 `object_shared` 零拷贝树载荷。

---

## 十、 16 分片抗扫描 `ShardedSieveCache`

[`../crates/fg-pools/src/sieve_sharded.rs`](../crates/fg-pools/src/sieve_sharded.rs) 实现 16 分片（`max_bytes >= 16 KiB`）抗扫描字节预算缓存：采用分片 `RwLock` + 槽位 `AtomicBool` 读锁标记实现稳态零写锁竞争命中，通过 `hash_sieve_key(key) >> 32` 中位比特路由分片以正交隔离分片内哈希桶碰撞，并在全局超限时按字节比例跨**非源分片**执行全局预算淘汰（最小记账权重 `1 B`，全程溢出安全算术）。该缓存已统一覆盖 `OdbRouter`、`LooseOdb`（含 `without_cache`）、`PackFile` 与守护进程 `DaemonHotCaches`。

> 上述三大子系统及双轨发行版打包详情请参阅 [`17-dag-revset-sieve-cache-and-distribution-guide.md`](17-dag-revset-sieve-cache-and-distribution-guide.md)。

---

## 十一、 零依赖 SIMD 内核、多阶段差分与 DOD 内存布局

- **`fg-core::simd` 运行时分级原语**（[`../crates/fg-core/src/simd/mod.rs`](../crates/fg-core/src/simd/mod.rs)）：基于 `OnceLock<CpuCaps>` 分发 3 路 PCLMULQDQ+SSE4.2 Castagnoli CRC32C（`crc32c`、`>= 1024 B` 并行折叠，实测 `2.29 us/op` / `28.64 GB/s`）、AVX2 32B 公共前后缀比对（`common_prefix_len_simd`，实测 `1.09 us/op` / `60.32 GB/s`）、AVX2 文本/换行/NUL 扫描（`scan_text_stats_simd`、`find_newlines_into`、`contains_zero_byte_simd`）以及 2 字节 8 桶 Teddy 多模式预过滤（`TeddyPrefilter`，驱动 `secrets.rs` 达 `979.47 MB/s`）。
- **DOD 零拷贝布局与无锁并行池**：[`FlatIndxView`](../crates/fg-native/src/sections/indx_flat.rs) 以 4 B 偏移索引实现 `INDX` 零 `String` 分配随机读取与二分检索（5,000 条目 `695.23 us/op`）；[`morsel_pool.rs`](../crates/fg-pools/src/morsel_pool.rs) 采用原子游标 `AtomicUsize::fetch_add` 无锁并行切分；[`math.rs`](../crates/fg-core/src/math.rs) 提供栈 `[u8; 10]` 双射变长整数与 4 路 ASCII 直方图熵。

> 完整 SIMD 内核、VSCode 同构多阶段差分（含可选 `wasm` 特性）、DOD 布局、搬移守恒 5D ELOC 与 `taxis bench --simd` 基线请参阅 [`19-simd-kernels-advanced-diff-and-dod-architecture.md`](19-simd-kernels-advanced-diff-and-dod-architecture.md)。
