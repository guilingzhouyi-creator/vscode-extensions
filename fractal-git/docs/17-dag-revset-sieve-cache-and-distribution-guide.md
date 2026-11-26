# 17. 统一 DAG 祖先判定、CSR+RoaringBitmap Revset、16 分片 SIEVE 缓存与双轨发行打包指南

> **所属模块**：`fractal-git/docs/`
> **权威源码**：[`crates/fg-algorithms/src/traverse/corrected_date_index.rs`](../crates/fg-algorithms/src/traverse/corrected_date_index.rs)、[`crates/fg-algorithms/src/query/revset.rs`](../crates/fg-algorithms/src/query/revset.rs)、[`crates/fg-algorithms/src/query/revset_csr.rs`](../crates/fg-algorithms/src/query/revset_csr.rs)、[`crates/fg-algorithms/src/query/revset_graph.rs`](../crates/fg-algorithms/src/query/revset_graph.rs)、[`crates/fg-storage/src/commit_graph.rs`](../crates/fg-storage/src/commit_graph.rs)、[`crates/fg-pools/src/sieve_sharded.rs`](../crates/fg-pools/src/sieve_sharded.rs)、[`src/bin/taxis_cmd/commit_walk_ancestry.rs`](../src/bin/taxis_cmd/commit_walk_ancestry.rs)、[`src/bin/taxis_cmd/daemon_hot_cache.rs`](../src/bin/taxis_cmd/daemon_hot_cache.rs)、[`src/bin/taxis_cmd/view_cmd/revset_graph.rs`](../src/bin/taxis_cmd/view_cmd/revset_graph.rs)、[`crates/fg-core/src/diagnostics/sink.rs`](../crates/fg-core/src/diagnostics/sink.rs)
> **关联规约**：[`05-advanced-algorithms-and-poset-mathematics.md`](05-advanced-algorithms-and-poset-mathematics.md)、[`09-test-cache-and-telemetry-audit-spec.md`](09-test-cache-and-telemetry-audit-spec.md)、[`14-materialized-ring-cache-and-ephemeral-overlay.md`](14-materialized-ring-cache-and-ephemeral-overlay.md)、[`15-generalized-taxonomy-hooks-and-loose-object-model.md`](15-generalized-taxonomy-hooks-and-loose-object-model.md)
> **领域治理规则**：`FGT-ALG-001`、`FGT-STO-001`、`FGT-PRF-001`、`FGT-COR-001`

---

## 一、 统一 DAG 祖先判定与 `CommitGraph` 加速链路

### 1.1 `CcdIndex::from_table` 泛化与零拷贝构建

[`CcdIndex`](../crates/fg-algorithms/src/traverse/corrected_date_index.rs) 维护提交 DAG 的单调校正提交日期（CCD v2）索引（节点上限 `MAX_INDEXED_COMMITS = 2_000_000`）。其核心构建入口已泛化为接受任意哈希器 `S: BuildHasher`：

```rust
pub fn from_table<S: BuildHasher>(
    table: &HashMap<Oid, (Vec<Oid>, u64), S>,
    tips: &[Oid],
) -> FractalResult<Self>
```

- **零拷贝消除转换开销**：CLI 遍历层（[`src/bin/taxis_cmd/commit_walk.rs`](../src/bin/taxis_cmd/commit_walk.rs) 中的 `build_ccd_index`）直接使用基于 `FastOidHasher` 的 `FastOidMap<(Vec<Oid>, u64)>` 组装内存表，并按引用直接传入 `CcdIndex::from_table(&table, tips)`，免除了向标准 `SipHash` `HashMap` 重建拷贝的 $O(V)$ 内存与哈希开销；
- **内部共享拓扑排序**：`from_table` 与区间索引入口 `build_windowed` 共用 `from_table_inner<S: BuildHasher>` 与 `topological_order_from_table<S: BuildHasher>`，保持一致的环检测、缺失父提交校验与 `SmallParentList` 内联存储（`0..=2` 个父提交零堆分配）。

### 1.2 `CommitGraphReader::get_generation_and_parents` 与世代饱和守卫

[`crates/fg-storage/src/commit_graph.rs`](../crates/fg-storage/src/commit_graph.rs) 解析标准 Git `CGPH` 二进制 `commit-graph` 文件（验证魔数、版本 `1`、SHA-1 尾校验和及 `OIDF`/`OIDL`/`CDAT`/`EDGE` 块边界）：

- **零堆分配联合读取**：`CommitGraphReader::get_generation_and_parents(&self, position: usize) -> Option<(u32, SmallParentList)>` 直接从 36 字节 `CDAT` 记录切片解码 30 位拓扑世代号（`CDAT[28..32] >> 2`）与父提交列表（0–2 个父提交直接内联在 `SmallParentList`，3+ 个章鱼合并父提交经 `EDGE` 块解析），不分配完整 `CommitGraphEntry`（省去 `tree_oid` 与 `Vec<Oid>` 堆分配）；
- **世代饱和哨兵守卫（`MAX_COMMIT_GRAPH_GENERATION = 0x3fff_ffff`）**：Commit-Graph v1 仅以 30 比特存储世代号，饱和值 $2^{30} - 1$（`0x3fff_ffff`）与未计算值 `0` 均不再满足严格单调剪枝不变量。判定逻辑仅在 `0 < generation < MAX_COMMIT_GRAPH_GENERATION` 时启用世代剪枝。

### 1.3 `commit_walk_ancestry.rs` 统一路由与多命令接入

[`src/bin/taxis_cmd/commit_walk_ancestry.rs`](../src/bin/taxis_cmd/commit_walk_ancestry.rs) 将所有祖先可达性与最近公共祖先（Merge-Base）求解统一收敛到同一加速链路：

1. **`open_commit_graph(view)` 自包含图发现**：优先探测 `view.common_dir().join("objects/info/commit-graph")`，当不存在、损坏或为分裂链式图时再回退探测 `view.git_dir().join("objects/info/commit-graph")`；`try_open_self_contained_graph` 严格拒绝 `reader.base_graph_count() != 0` 的链式 `commit-graph`（防止将基文件位置号误读为本文件索引）。
2. **`is_ancestor_commit(view, ancestor, descendant)`**：
   - 相同 OID 立即返回 `true`；
   - 若存在有效自包含 `CommitGraphReader`，进入 `try_is_ancestor_via_commit_graph`：两端世代均满足 `is_prunable_generation` 时，若 `anc_gen >= desc_gen` 则 $O(1)$ 返回 `false`；否则经 `DagWalker::is_ancestor_with_generation_small` 执行最大堆剪枝搜索；
   - 若图缺失、世代饱和或遍历途中遇到图外提交（`incomplete == true`），自动降级到 `DagWalker::is_ancestor`，由 `read_commit_parents` 优先查图、未命中时再经 `view.object` 仅解析 `parent <hex>` 头行（`parse_commit_parents_only`，循环体零字符串堆分配）。
3. **`find_best_common_ancestors(view, left, right)`**：
   - 首选 `build_ccd_index(view, &[*left, *right])`（先用 `open_commit_graph` 预填内存表，再由 ODB 补齐新提交）并调用 `CcdIndex::merge_bases` 在 $O(V + E)$ 内求出全部极小公共祖先；
   - 当遇到浅克隆（shallow）或部分对象缺失导致 `build_ccd_index` 返回错误时，无缝降级为 `find_merge_bases_partial`：通过 `collect_local_ancestors` 分别收集两侧本地可读祖先交集，再沿缓存父边标定被支配节点（`dominated`），返回全部非支配极小公共祖先。
4. **全 CLI 统一接线点**：
   - [`src/bin/taxis_cmd/refs.rs`](../src/bin/taxis_cmd/refs.rs)：`taxis merge-base --is-ancestor` 与 `taxis merge-base <a> <b>`；
   - [`src/bin/taxis_cmd/remote_sync_push.rs`](../src/bin/taxis_cmd/remote_sync_push.rs)：非 `--force` 推送前的快进（fast-forward）祖先校验；
   - [`src/bin/taxis_cmd/branch.rs`](../src/bin/taxis_cmd/branch.rs)：`is_branch_merged_into_head`（支撑 `taxis branch -d` 安全删支判断）；
   - [`src/bin/taxis_cmd/repo_view.rs`](../src/bin/taxis_cmd/repo_view.rs)：`resolve_advanced_cell_head` 判断 `main`/`trunk` 是否已落后于活跃 `refs/fractal/cell/<cell>/main`。

---

## 二、 密集 CSR + `RoaringBitmap` Revset 查询引擎

### 2.1 查询编译与求值流水线

[`fg-algorithms::query::revset`](../crates/fg-algorithms/src/query/revset.rs) 实现兼容 `jj` 语义的组合式 Revset 引擎，覆盖 `all()`、`none()`、`heads()`、`roots()`、`merges()`、`parents(x)`、`children(x)`、`ancestors(x)`、`descendants(x)`、`files(<fileset>)`、`x::y`（`DagRange`）、`x..y`（`HalfOpenRange`）、`~x`、`x & y`、`x ~ y`、`x | y` 与符号字面量（`@`/`HEAD`/分支/短 OID）：

```mermaid
flowchart LR
    Q["Revset 表达式文本"] --> P["revset_parser.rs 解析为 RevsetExpr AST"]
    P --> D1["revset_csr.rs: 从 all_heads() + HEAD 发现可达提交 (0..reachable_len)"]
    D1 --> D2["collect_missing_symbol_seeds: 补充不可达显式 Symbol (reachable_len..N)"]
    D2 --> CSR["两遍线性计数 + 原地压实构建扁平 CSR (parent_ids / child_ids)"]
    CSR --> GI["revset_graph.rs: GraphIndex (dense u32 + all_bitmap)"]
    GI --> PD{"And / Diff / Not 含 Files 谓词?"}
    PD -- "是" --> F["对称谓词下推 filter_bitmap_by_fileset"]
    PD -- "否" --> BM["RoaringBitmap 集合代数与迭代 CSR 扩展"]
    F --> OUT["按确定性 u32 索引序映射回 Vec&lt;Oid&gt;"]
    BM --> OUT
```

### 2.2 扁平 CSR、不可达符号隔离与对称谓词下推

- **零单节点堆分配扁平 CSR（[`revset_csr.rs`](../crates/fg-algorithms/src/query/revset_csr.rs)）**：`collect_csr_data` 将每个发现的 `Oid` 映射为紧凑 `u32` 索引，先遍历 `all_heads()` 与 `HEAD` 记录边界 `reachable_len`，再通过 `collect_missing_symbol_seeds` 迭代扫描 AST 中的 `RevsetExpr::Symbol` 补充未从任何 tip 可达的显式提交，存入 `reachable_len..oids.len()`。随后通过两遍线性计数与一次原地去重压实构建 `parent_offsets`/`parent_ids`（及原始 `parent_counts: Vec<u16>`）与反向 `child_offsets`/`child_ids`，全程无每节点 `Vec` 分配。
- **不可达符号隔离（[`revset_graph.rs`](../crates/fg-algorithms/src/query/revset_graph.rs)）**：
  - `GraphIndex::all_bitmap` 仅初始化区间 `0..reachable_len`，确保 `all()`、`roots()`、`merges()` 与补集 `~x` 不被孤立显式符号污染；
  - `eval_tips`（`heads()`）仅扫描 `0..reachable_len` 且要求所有 `children_of(idx)` 均满足 `child >= reachable_len`，避免孤立符号的子提交伪装为普通分支阻塞或掩盖真实分支顶端。
- **对称 `Files` / `Not(Files)` 谓词下推（[`revset.rs`](../crates/fg-algorithms/src/query/revset.rs)）**：
  - 求值 `files(<fileset>)` 需要解包比较提交树，代价远高于纯拓扑位图运算；
  - `eval_and_bitmap` 将 `(other, Files(fs))`、`(Files(fs), other)`、`(other, Not(Files(fs)))` 与 `(Not(Files(fs)), other)` 统一重排：先纯位图求值 `other` 得到候选集 `candidates`，再调用 `filter_bitmap_by_fileset(graph, index, (&candidates, fs, want_match))` 仅对候选提交触发 `commit_touches_fileset`；
  - `RevsetExpr::Diff(left, right)` 同样对 `(lhs, Files(fs))` 与 `(Files(fs), rhs)` 执行候选集下推，避免全历史树对比。

### 2.3 `RepoRevsetGraph` ODB 适配器

[`src/bin/taxis_cmd/view_cmd/revset_graph.rs`](../src/bin/taxis_cmd/view_cmd/revset_graph.rs) 为 `taxis view commits` 提供 `RevsetGraph` 实现：

- **共享 `CommitGraphReader`**：构造时调用 `open_commit_graph(view)` 并过滤 `base_graph_count() == 0`，使 `parents()`、`is_commit()` 与 `commit_meta()` 优先零解析命中 `commit-graph`；
- **单次解码元数据缓存**：`meta_cache: RefCell<FastOidMap<(Oid, SmallParentList)>>` 缓存每个提交的 `(tree_oid, parents)`，使拓扑发现阶段与后续 `files()` / `--scope` / `commit_summary_of` 展示阶段共享同一份解码结果；
- **`FastOidSet` 提示去重与零拷贝树读取**：`all_heads()` 通过 `FastOidSet` 去重 `head_commit()` 与 `list_all_refs()` 中的提交提示；`commit_touches_fileset` 与 `commit_touches_scope` 通过 `view.object_shared` 直接借用 `Arc<[u8]>` 树载荷传入 `tree_diff_touches_fileset` / `tree_diff_touches_scope`，并在单父提交 `parent_tree == tree` 时直接短路返回 `false`。

---

## 三、 16 分片抗扫描 `ShardedSieveCache` 与全链路缓存统一

### 3.1 `fg-pools::ShardedSieveCache` 核心设计

[`crates/fg-pools/src/sieve_sharded.rs`](../crates/fg-pools/src/sieve_sharded.rs)、[`sieve_ring.rs`](../crates/fg-pools/src/sieve_ring.rs) 与 [`sieve_ring_inner.rs`](../crates/fg-pools/src/sieve_ring_inner.rs) 实现了基于 SIEVE（NSDI '24）算法的多分片字节预算缓存：

- **自适应分片与读锁零竞争**：当总预算 `max_bytes >= MIN_SHARDED_BUDGET_BYTES`（`16 KiB`）时启用 `DEFAULT_SHARD_COUNT = 16` 个独立 `RwLock<SieveInner<K, V>>` 分片（否则退化为 `1` 分片）。槽位 `SieveSlot` 内置 `visited: AtomicBool` 与侵入式双链表索引（`head`/`tail`/`hand` + `free_slots` 空闲槽位复用栈）。`get` / `get_cloned` 仅持分片 `.read()` 共享锁并执行 `slot.visited.store(true, Ordering::Relaxed)`，稳态命中零写锁竞争、零链表指针搬移，从根本上避免大范围顺序扫描驱逐高频热点；
- **中位比特分片路由**：通过 `((hash_sieve_key(key) >> 32) as usize) & self.shard_mask`（基于 `SieveHasher` 乘加混合，常量 `0x517c_c1b7_2722_0a95`）选取分片索引，高 32 位与分片内 `HashMap` 使用的低位哈希正交解耦，防止分片内哈希桶碰撞聚集；
- **最小记账权重与溢出安全算术**：所有条目记账字节通过 `size_bytes.max(1)` 钳位下界为 `1 B`（防止零字节对象绕过容量控制无限驻留），更新与插入路径使用 `checked_add`、`saturating_add` 与 `saturating_sub` 防护整数溢出；
- **非源分片按字节比例全局淘汰**：单次插入先满足单分片预算 `shard_budget = (max_bytes / shard_count).max(accounted_bytes)` 并更新全局原子计数 `total_bytes: AtomicUsize`；若全局超出 `max_bytes`，`enforce_global_budget(origin_shard)` 按 `offset in 1..shard_count` 仅清扫**非源分片** `(origin_shard + offset) & shard_mask`，每次按剩余分片均摊目标 `target = (excess / remaining_shards).max(1)` 调用 `evict_up_to_bytes`（最多 `shard_count * 4` 轮），既严格收敛总内存上限又避免立即驱逐刚写入源分片的新热点。

### 3.2 存储与守护进程全链路缓存统一清单

| 所属组件 | 源码位置 | 缓存键 / 值类型 | 默认字节预算与策略要点 |
| :--- | :--- | :--- | :--- |
| **`OdbRouter`** | [`crates/fg-storage/src/backends/odb_router.rs`](../crates/fg-storage/src/backends/odb_router.rs) | `ShardedSieveCache<Oid, CachedObject>`（含 `Arc<[u8]>`） | `DEFAULT_ROUTER_CACHE_BYTES = 64 MiB`，支撑 `read_shared` 零拷贝返回；`with_cache_budget(..., 0)` 可关闭 |
| **`LooseOdb`** | [`crates/fg-storage/src/loose.rs`](../crates/fg-storage/src/loose.rs) | `ShardedSieveCache<Oid, Arc<[u8]>>` | `DEFAULT_ODB_CACHE_BYTES = 32 MiB`；提供 `LooseOdb::without_cache` 供短生命周期写入器与降级读取器零分配复用 |
| **`PackFile`** | [`crates/fg-storage/src/backends/pack_file.rs`](../crates/fg-storage/src/backends/pack_file.rs)<br>[`pack_inflate_cache.rs`](../crates/fg-storage/src/backends/pack_inflate_cache.rs) | `delta_cache: ShardedSieveCache<u64, CachedDeltaEntry>`<br>`index_objects`: `by_offset` + `by_oid` | `DELTA_BASE_CACHE_BYTES = 32 MiB`（单基对象上限 `MAX_CACHED_DELTA_BASE_BYTES = 8 MiB`）；`INDEX_CACHE_BUDGET_BYTES = 64 MiB`；配合线程局部 `PACK_SCRATCH`（`16 KiB` 读缓冲 + `64 KiB` 解压预留）消除每对象 zlib/缓冲区分配 |
| **`DaemonHotCaches`** | [`src/bin/taxis_cmd/daemon_hot_cache.rs`](../src/bin/taxis_cmd/daemon_hot_cache.rs)<br>[`src/bin/taxis_cmd/daemon_runtime.rs`](../src/bin/taxis_cmd/daemon_runtime.rs) | `blobs: ShardedSieveCache<Oid, Arc<[u8]>>`<br>`preflight: ShardedSieveCache<Oid, FlattenedCommitTree>` | `blobs` 默认 `64 MiB`（`MAX_DAEMON_HOT_BLOB_BYTES = 256 KiB`）；`preflight` 默认 `16 MiB` 缓存扁平提交树 `Arc<BTreeMap<String, FlattenedTreeEntry>>`，已接入 `DaemonHotCore::collect_guard_payloads` 与 `clear_on_pack_refresh`，`loose_fallback` 采用 `LooseOdb::without_cache` 避免重复分配 32 MiB 环 |

---

## 四、 双轨发行版打包、工具链与日志体积治理指南

### 4.1 Cargo Feature 矩阵与分层 Profile 设计

[`Cargo.toml`](../Cargo.toml) 与 [`.cargo/config.toml`](../.cargo/config.toml) 定义了开发、极速迭代与双轨发行打包的完整编译矩阵：

| 构建模式 / 预设 | Cargo 参数组合 | 启用特性 | 设计定位与体积/性能取舍 |
| :--- | :--- | :--- | :--- |
| **开发默认 (`default`)** | `cargo build` / `cargo test` | `ast-gate`, `mimalloc`, `network`, `archive` | 含全量运行时能力；`[profile.dev]` 配置 `debug = "line-tables-only"`（Windows GNU 下调试产物缩小约 70%，保留完整 `file:line` panic 回溯），同时将 `zlib-rs`/`flate2`/`sha1`/`sha2`/`roaring`/`imara-diff`/`oxc_*` 固定在 `opt-level = 2` |
| **含 AST 发行版 (`dist-ast`)** | `--profile release-compact --no-default-features --features dist-ast` | `ast-gate`, `mimalloc`, `network`, `archive` | 完整 CLI + Oxc JS/TS & `syn` Rust 深度 AST 门禁，剔除 `bench` 压测夹具与测试符号 |
| **轻量全能发行版 (`dist-slim`)** | `--profile release-compact --no-default-features --features dist-slim` | `mimalloc`, `network`, `archive` | 保留词法门禁、密钥/Shell 污点、`mimalloc` 与归档能力，裁剪 `oxc_*`/`syn` AST 解析器体积 |
| **极简纯本地 (`minimal`)** | `--profile release-compact --no-default-features` | 无 | 仅保留本地核心存储与词法门禁，剔除 `ast-gate`/`mimalloc`/`network`/`archive` |
| **开发压测 (`bench`)** | `--features bench` | 叠加 `fg-algorithms/bench`, `fg-storage/bench` | 仅限基准测试与开发验证，**严禁**进入任何 `target/dist/` 发行产物 |

**两档 Release Profile 与工具链配置要点**：
- **`[profile.release]`**（速度优先）：`opt-level = 3`、`lto = "fat"`、`codegen-units = 1`、`strip = "symbols"`，同时将冷门治理/序列化/AST 依赖（`fg-gate`、`fg-transport`、`fg-topology`、`serde*`、`chrono`、`oxc_*`、`syn`）设为 `opt-level = "s"` 以削减单态化膨胀；
- **`[profile.release-compact]`**（发行体积最小化）：继承 `release`，将根 CLI 分发包切换为 `opt-level = "z"` 与 `panic = "abort"`（剥离 `.eh_frame` 展开表），同时显式保留全部热内核与底层算法依赖（`fg-core` 至 `fg-storage`、`zlib-rs`、`flate2`、`sha1`、`sha2`、`roaring`、`imara-diff`、`memchr`、`hashbrown`、`foldhash`、`smallvec`、`parking_lot`、`mimalloc`、`libmimalloc-sys`）在 `opt-level = 3` + Fat LTO；
- **`[profile.release-fast]`**：`lto = "thin"` + `codegen-units = 4`，用于本地或受限构建机快速发布验证；
- **微架构与链接器卫生**：[`.cargo/config.toml`](../.cargo/config.toml) 为 x86/x86_64 统一启用 `-C target-cpu=x86-64-v2`（硬件 `popcnt`/`crc32q`/`sse4.2`，同时保持跨机可移植性）；打包脚本显式设置 `CARGO_INCREMENTAL=0` 以保证 `sccache` 缓存清洁命中；在 Windows GNU (`x86_64-pc-windows-gnu`) 工具链下，通过工具链配置或 `RUSTFLAGS` 启用 `-C link-self-contained=yes`，确保静态内嵌 MinGW 运行时，分发单文件二进制可在无外部 MinGW DLL 环境下独立运行。

### 4.2 一键双轨构建脚本与实测产物基线

仓库提供跨平台同构打包脚本 [`scripts/ps1/build-dist.ps1`](../scripts/ps1/build-dist.ps1)（`-Variant all|ast|slim`）与 [`scripts/sh/build-dist.sh`](../scripts/sh/build-dist.sh)（`--all|--ast|--slim`），自动执行以下发布卫生门禁：

1. 以 `--profile release-compact --no-default-features --features <dist-ast|dist-slim>` 编译并产出至 `target/dist/`；
2. 校验产物 `--version` 输出的 `build_features:` 同时满足 `profile=release` 与 `bench=false`；
3. 验证 `bench` 子命令返回非零退出码（确认压测分发分支已彻底编译期剔除）；
4. 扫描二进制 ASCII 镜像，确认不含任何测试/基准残留符号（`TaxisBenchmarkSuite`、`generate_monorepo_trees`、`generate_diamond_dag`、`E2eBenchmarkRunner`、`test_support`）；
5. `build-dist.ps1` 输出产物字节数、MiB 与 SHA-256 校验前缀，并在 `-Variant all` 完成后自动清理遗留的单轨产物 `target/dist/taxis.exe`。

**Windows 实测 `release-compact` 双轨发行体积**（`target/dist/` 实测）：

| 发行产物 | Feature 预设 | 实测字节数 | 实测 MiB |
| :--- | :--- | :---: | :---: |
| **`taxis-ast.exe`** | `dist-ast` | `7,127,552 B` | `6.80 MiB` |
| **`taxis-slim.exe`** | `dist-slim` | `6,224,384 B` | `5.94 MiB` |

### 4.3 `RotatingLogSink` 体积封顶 vs `.taxis/diagnostics/` 7d/14d GC

Taxis 对诊断与操作日志实行两套职责正交、体积严格受控的治理机制：

| 维度 | `RotatingLogSink`（运行时诊断日志） | `.taxis/diagnostics/{ops,anomalies}/`（结构化操作日志 GC） |
| :--- | :--- | :--- |
| **源码位置** | [`crates/fg-core/src/diagnostics/sink.rs`](../crates/fg-core/src/diagnostics/sink.rs)<br>[`crates/fg-core/src/diagnostics.rs`](../crates/fg-core/src/diagnostics.rs) | [`crates/fg-storage/src/log_gc/mod.rs`](../crates/fg-storage/src/log_gc/mod.rs)（详见 [`15`](15-generalized-taxonomy-hooks-and-loose-object-model.md)） |
| **默认落盘路径** | `.taxis/diagnostics/taxis.jsonl`（及 `.1`/`.2` 轮转备份，支持 `--log-file` / `TAXIS_LOG_FILE`） | `diagnostics/ops/YYYY-MM-DD.{ndjson,lzc}` 与 `diagnostics/anomalies/anom-YYYY-MM-DD.ndjson` |
| **体积封顶策略** | 单文件上限 `DEFAULT_MAX_LOG_BYTES = 1 MiB`（`1,048,576 B`），最多保留 `DEFAULT_MAX_BACKUPS = 2` 份轮转备份；**硬上限恒为 `3 MiB`** | 热区（`< 7d`）超过 `max_hot_disk_bytes`（默认 `4 MiB`）自动触发提前滚动压缩；`7..14d` 三级有损 `.lzc` 衰减；`>= 14d` 常规段删除；`±3d` 异常上下文与安全异常永久免疫 GC |
| **热路径设计** | 惰性打开文件句柄，复用 `line_buf: Vec<u8>` 序列化单行 JSONL，写前检查 `current_size + len > max_bytes` 立即轮转 | JJ 风格单行紧凑视图（约 15–25 Tokens/条），面向 AI Agent 上下文窗口与长期演进回溯 |
