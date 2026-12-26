# 三项目下一轮算法与架构优化

2026-12-01。基线为 `da7be005` 及当前工作区改动。本文给出调查结论、原型边界和验收顺序。上一轮已落地的优化与回归结果见[工程研究记录](./proof-inspired-algorithm-research.md)，数学来源见[数学阅读笔记](./alpoge-rh-mathematics.md)。

## 实施顺序

| 优先级 | 最小交付 | 推进条件 |
| --- | --- | --- |
| P0 · Taxis | 只读支持 Git split commit-graph 链，复用现有查询图适配层 | 链式图和对象数据库路径输出一致，实际分层读取能减少对象解压和端到端耗时 |
| P0 · Auto | 收敛 Oxc 投影与物化差异，测量增量复用、词法特征和插件分流 | 在真实语料上实现对等，并定位占用明显的分支，再确定是否改表示层 |
| P1 · WebGames | 冷查询低位同余筛原型 | 保留有效桶和回调顺序，在 Godot 实测减少耗时并限制更新开销 |
| P1 · Taxis | 复用审计缓存计算的逐片 SHA‑1 | 审计调用点的并行修改完成对齐，清单字节和证据收据通过差分 |
| P2 · 按测量投入 | Taxis 文件条件短路和 CSR 直接位置读，Auto 词法特征融合及 AST 投影细化 | 对应阶段在 P0 分解测量中占据主要耗时 |

## Taxis · 先接入现有 Git 图数据

### 已观察到的缺口和单文件对照

工作区存在四层 `commit-graph-chain`，系统 Git 的 `git commit-graph verify` **PASS**。常规单文件 `.git/objects/info/commit-graph` 缺失。`open_commit_graph` 只试 common/local 的单文件，当前父边解析还把父位置限定在文件内。这意味着正常工作区依然走对象路径，链文件的索引已存在但查询入口用不到。[打开入口](../../fractal-git/src/bin/taxis_cmd/commit_walk_ancestry.rs#L202) · [本地父位置解析](../../fractal-git/crates/fg-storage/src/commit_graph.rs#L469) · [查询适配层](../../fractal-git/src/bin/taxis_cmd/view_cmd/revset_graph.rs#L27)

现有 `taxis.exe` release 二进制的隔离对照使用同一份 Git 本地镜像，3,689 个可达提交、两份 pack。只切换单文件图有无，1 轮预热后 7 轮交替，进程启动、读取和 JSON 计入 wall time。四组命令以 `-n 10` 输出，所有对应 JSON 逐字节一致。单文件图 222,504 B，Git 构建一次耗时 164.64 ms。本实验使用工作区现有的 2026-11-28 release 产物，既没有重编当前 Rust 源码，也没有实现或测量 split reader。

| 工作负载 | 无图中位数（范围） | 单文件图中位数（范围） | 中位耗时比 |
| --- | ---: | ---: | ---: |
| `all()` | 137.79 ms（128.94–145.62） | 19.04 ms（17.21–22.75） | 7.24× |
| `ancestors(@)` | 123.71 ms（115.56–126.22） | 16.61 ms（15.31–20.13） | 7.45× |
| 实际 OID 的 `A :: B` | 135.66 ms（131.10–148.00） | 18.38 ms（17.36–20.88） | 7.38× |
| `all() & files(root:fractal-git)` | 249.70 ms（237.90–265.34） | 149.24 ms（133.00–154.58） | 1.67× |

复现时使用 `git clone --mirror --no-hardlinks -- <repo> <scratch>` 创建独立对象镜像，再用 `git --git-dir <scratch> commit-graph write --reachable` 生成单文件图并校验。在镜像目录内移动生成的图文件，对两路运行 `taxis --log-level=off --git-dir <scratch> --json view commits --revset <expr> -n 10` 并比较完整输出。共享对象的试验镜像未满足此 CLI 的文件过滤读取条件，跨盘硬链接也失败。区间端点由 `git rev-parse` 先求 OID，运算符两侧保留空格。两种失败的输入未计入数据。

### 第一个原型

1. 在 `fg-storage` 增加私有的链式读取表示。链顺序为底层到顶层，以每层提交数构建前缀 `[0, n₀, n₀+n₁, …]`。全局父位置通过一次二分得到所属层，再减前缀得到层内位置。OID 查找复用各层 OIDF/OIDL，先以简单逐层查找起步。查询阶段测命中层数后，再决定是否有必要增加 OID 到位置的索引。[图位置和 OID 查找](../../fractal-git/crates/fg-storage/src/commit_graph.rs#L487)
2. 校验链清单、层号、文件哈希标识、`BASE` 依赖、全局位置、`EDGE` 八爪鱼合并、累计计数及仓库哈希域。缺层、读到更新中间态、未知能力或图没有覆盖的提交，走现有对象路径。保留单文件优先级、common/local 选择、refs 解析、可达性、输出排序及错误口径。代际值仅在支持的范围内提供剪枝证据，饱和值和缺值沿用既有回退。[祖先判定](../../fractal-git/src/bin/taxis_cmd/commit_walk_ancestry.rs#L24)
3. 第一次接线沿用现在的 `RevsetGraph` 与 CSR。测 graph hit/miss、查找层数、父边/对象解码数、峰值内存、冷启动和 P50/P95。用同一重编二进制对比无图、单文件、split 三路。在 Git 生成的两层/多层、跨层边、合并和未覆盖 HEAD 上比较全量提交顺序、计数、错误以及 CLI JSON。覆盖读时并发换链和外部落后图。先在这个仓库复验，再加大历史与多 refs 样本。

### 后续优化

- 图命中后仍有 `parents().to_vec()` 和 CSR 数据搬运。若测量超过对象占比下降后的主要成本，尝试对私有采集器复用小父表，图覆盖完整的查询直接写稠密父位置。保留 trait 调用者契约，保留标记可达集合。原始图位置给索引，查询还需要维持发现、引用与排序语义。[现有父表读取](../../fractal-git/src/bin/taxis_cmd/view_cmd/revset_graph.rs#L154) · [CSR 采集](../../fractal-git/crates/fg-algorithms/src/query/revset_csr.rs#L189)
- 上表文件过滤仍有约 149 ms。先按提交、父树、精确路径谓词计时，查看已有相同树跳过与目录域剪枝。可在单次查询内缓存 `(父树 OID, 当前树 OID, 谓词身份)` 的已完成纯结果，先测重复率再决定。先拒绝拿 Git changed-path Bloom 对任意 fileset 求负证书。merge 的任意父树差分、glob、否定谓词需要独立条件证明。[提交文件过滤](../../fractal-git/src/bin/taxis_cmd/view_cmd/revset_graph.rs#L195) · [树投影差分](../../fractal-git/crates/fg-algorithms/src/traverse/projection_diff.rs#L104)
- 审计摘要复用保持每片 `(路径, 内容, SHA‑1)` 来自同一遍历。复用必须保留重复路径的稳定次序、清单编码和最终 SM3。工作树的 `eval.rs`、`cai_eval.rs` 仍有并行修改，本轮只保留已验证设计。缓存实例之外也必须能走完整审计。当前约 0.12 ms 的热样本差值来自上一轮合成实验，不能外推到仓库整体。[摘要实验](./proof-inspired-algorithm-research.md#2026-11-30-全套验证配对回归与后续收口)

## Auto · 先修投影对等，再细化表示

当前构建产物上的 A/B 扫描 `auto-refactor/src/**/*.ts` 共 688 文件。使用 `scan` API、1 worker、关闭结果缓存及 warm，独立 Node 进程，1 轮预热后交替 5 轮。`AR_FASTPATH=0` 物化中位 9,375.62 ms、Node 峰值 RSS 中位 592,588 KiB、3,559 条诊断。`AR_FASTPATH=1` 投影中位 9,300.28 ms、峰值 RSS 中位 577,944 KiB、3,558 条诊断。诊断和文件指标的组合哈希在各自路径内稳定，两路对等 **FAIL**。时间差约 0.8%，RSS 差约 2.5%。本轮没有重编所有产物，数字用于定位已有路径，正式验收应固定重编产物再测。

逐项对照发现文件指标一致，差异集中在 `large-file`。`analyzers-modern-architecture.ts` 的物化分支报 `lines 917 >= warn threshold 400`，投影分支没有该条。`constants-literal-helper.ts`、`rust-modern.ts`、`rust-adapter.ts`、`dual-track-test-evaluator.ts` 两路均报，但警告原因或详情变化。两文件独立复现了缺报以及 `rust-adapter.ts` 丢失行数原因。投影根目前只有 `kind`，而 `large-file` 把 `root.children` 的缺失当作可跳过分区的条件。分区器还读取顶层节点属性和行号，简单添加空 children 或只传布尔值不足以实现对等。[投影根](../../auto-refactor/src/core/ast/oxc-projector.ts#L225) · [门控消费端](../../auto-refactor/src/analyzers/large-file.ts#L613) · [分区遍历](../../auto-refactor/src/core/intelligence/zone-partitioner.ts#L393)

优先用 `large-file` 的聚焦 fixture 锁住可观测行为。原型比较两种输入：按需提供同序的顶层分区事实，或为该规则在确实需要时保守物化。先验证 `zone`、起始行、`embeddedTestLines` 和原因序列逐项一致，再比较构造成本。在单次扫描里不要为求分区重复调用解析器。修复通过之后再讨论进一步的兼容层退役。

`fastPathEnabled()` 目前明确默认启用。`prepareParse` 注释仍写默认关闭，实际函数对增量种子选物化路径，以复用函数子树。自定义或批分析器继续通过各自能力选择兼容路径。现有按文件的 masked source 和 `LineFeatureTape` 已懒生成并共享，批 TS 插件所需的 `SourceFile` 也已有独立懒加载入口。把这些路径当成新特性会导致重复实现。[开关实现](../../auto-refactor/src/core/ast/traverse.ts#L634) · [文件准备](../../auto-refactor/src/core/scanner/analyzer-runner.ts#L195) · [批插件入口](../../auto-refactor/src/core/scanner/batch-analyzer-runner.ts#L26)

1. 用 `FileExecutionObserver` 和实验计数定位快轨资格、增量种子、兼容原因。分离计数运行和无观察计时，分别比较冷全扫、变更函数的 diff、缓存重扫、有无批插件和不同 worker 数。输出原生解析、规范节点/函数子树物化、文本掩码、行特征、符号及字面量索引、片间消息和 GC/RSS。先用当前 Oxc 物化/投影开关构造 A/B，再对照 `bypassPreflight` 识别词法筛选差异。[执行观察器](../../auto-refactor/src/core/review/analyzer-execution.ts#L29) · [已有快轨对照](../../auto-refactor/tests/unit/scanner/oxc-keypoints-parity.test.ts#L34)
2. 若 mask 和行特征两次字符访问占比高，先在当前扫描器内合并一个语种、一个现有掩码预设的产出，保留原 UTF‑16 偏移、换行、模板插值和字符串/注释语义。只在消费者要求时物化原行、掩码行和紧凑 flags/indent。默认轻配置不得为未使用的列付出代价。若问题在重型 AST 投影，优先细化现有 `ProjectionPolicy` 与函数子树缓存，对齐既有局部消费者后再考虑扁平节点表。两条候选分开 A/B。[特征生成](../../auto-refactor/src/core/policy/source-mask.ts#L475) · [Oxc 投影器](../../auto-refactor/src/core/ast/oxc-projector.ts)
3. 每组对比完整 issue、详细位置、顺序、文件指标和语义事实。覆盖空配置、TSX/JS、多语种、CRLF/BOM/Unicode、自定义 analyzer、差分种子及 parse failure。比较端到端和阶段值。性能收益若只出现在禁用插件或极窄语料，生产开关仍沿用原能力边界。优先清理私有转发和误导注释。`ParserKind` 的 `typescript` 是公开输入别名，插件 `requiresSourceFile` 是既有契约，`AR_FASTPATH=0` 是对等基准与回退，当前均保留。[公开选项](../../auto-refactor/src/api.ts#L114) · [投影门控](../../auto-refactor/src/core/ast/traverse.ts#L672)

## WebGames · 用低位同余筛减少冷查询空桶探测

热路径继续使用双槽缓存。上轮稠密稳态 74.07 → 74.29 ms，同桶移动 332.13 → 309.11 ms。频繁换盒、命中缓存少及查询盒稀疏时，冷路径仍按 XYZ 枚举，字典访问量与盒体积成正比。直接换成坐标索引可能改次序。用当前 XOR 键手工验证了 `(1, 1, 0)` 和 `(-1, -1, 0)` 同为 `88192194`，所以只看真实坐标占用也会漏掉既有别名带来的访问。[桶构建](../../WebGames/backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd#L122) · [冷热分流](../../WebGames/backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd#L358)

**原型算法。** 设模数 32，维护现有非空哈希键的 32 个低位计数及占用位图。固定一行 `(x,y)` 的 `hxy`。Z 常量 `83492791` 为奇数，模 32 的逆元为 7。若某低位 `r` 有占用，候选 Z 必须满足 `z mod 32 = 7 × (r XOR (hxy mod 32)) mod 32`。选择相对于 `min_z` 的非负余数，按从小到大枚举，再每 32 步推进。仍用完整整数哈希查字典。每个有效桶的原访问以相同位置保留，重复访问也保留。行无收益时继续原扫描。计数只在哈希键从无到有或从有到无时改变，桶内增删和次序不变。

**整数模型。** 固定种子 `281047`，LCG `s ← (1664525s + 1013904223) mod 2^32`，用高 16 位取样。600 个包含负坐标、至少一个碰撞样本的盒，与完整 XYZ 扫描比较有效哈希访问序列。317 次有效桶访问逐项一致，字典探测从 479,451 降为 255,661（−46.7%）。这是构造稀疏数据上的探测计数，Godot wall time、生产占用饱和度和更新摊销 **NOT RUN**。[模型脚本](./experiments/grid-residue-sieve-model.cjs)

**最小 Godot 原型。** 只在冷分支对长 Z 行、低位图明显稀疏时开启。避免在每行创建数组、排序或重复求逆，尝试复用固定容量暂存或已有位操作。采集 z-span、占用位数、盒内格数、完整哈希探测数与桶增删频率。分别配对稳态、移动稀疏、稠密、跨桶 churn、负坐标和哈希碰撞。按顺序比较回调及清理 token，并覆盖重入、无效 Callable、距离边界和清理后缓存失效。若低位常饱和、实际收益被准备和维护成本抵消，保留现路径。

## 数学迁移与共同验收

当前候选分别用了三个可独立证明的结构：前缀分块定位、对同一输入保留足够统计量、按同余必要条件缩小候选。其正确性由有限索引和状态不变量给出。已有权重前缀矩原型只在查询确实是窗函数和/滑窗统计时进入实现，避免给提交、解析或派发热路径挂上无用的计数器。[数学与工程边界](./proof-inspired-algorithm-research.md#直接迁移截点核前缀矩与有界在线更新)

每次只切换一个变量，冻结输入、二进制和缓存策略。结果门槛先看语义差分，其次分阶段成本，再看全路径中位、尾部和存活内存。现有发布契约和回归阈值沿用。跨项目只复用验证方法与独立算法证明，各自保留原运行时和故障回退路径。

## 2026-12-01 实施与实测结果

1. **Taxis 原生 `.taxis` 基线与内核路径（PASS）**
   - [maintenance_ops.rs](../../fractal-git/src/bin/taxis_cmd/maintenance_ops.rs#L22-L162) 修复 `write_commit_graph_for_repo` 静默丢弃 `walk_commits` / `create_dir_all` / `write_to_file` 错误的问题，显式回传并在 `commit-graph write` 与 `maintenance run` 失败时报错退出。
   - [commit_graph.rs](../../fractal-git/crates/fg-storage/src/commit_graph.rs#L42-L60) 新增 `CommitGraphMeta` 与 `CommitGraphReader::get_meta`，在 `revset_graph.rs` 与 `commit_walk.rs` 消除标准 `<=2` 父提交的 `Vec<Oid>` 往返拷贝；[borrowed.rs](../../fractal-git/crates/fg-object/src/borrowed.rs) 提供 `SmallParentList::into_vec` 以消除循环内切片复制。
   - 221 提交纯原生 `.taxis` 仓库（含分支合并与 linked worktree，`commit-graph` 13,476 B，生成耗时 46.93 ms，7 轮独立 release 进程中位，输出与无图及过期图 JSON 逐字节一致）：`all()` 41.74 → 42.19 ms、`ancestors(@)` 42.02 → 38.27 ms、`A :: B` 39.21 → 32.95 ms（−16.0%）、`files(root:src/mod_b)` 63.88 → 54.87 ms（−14.1%）；`commit` 40.39 ms、`undo` 39.91 ms（`HEAD` 恢复一致）。
<!-- METRICS:IGNORE-HISTORICAL commit=5c6599d7f reason="dated benchmark and test-suite counts" -->
2. **Taxis 外部 `.git` split commit-graph 支持（PASS，与原生基线分开度量）**
   - [commit_graph.rs](../../fractal-git/crates/fg-storage/src/commit_graph.rs) 增加 `BASE` 块解析与复用父边解码器；新增 [commit_graph_chain.rs](../../fractal-git/crates/fg-storage/src/commit_graph_chain.rs) 实现 `CommitGraphChain`（限 64 层 / 256 MiB，校验 40 位十六进制层名、层尾校验和、累计位置及 `BASE` 前驱链）与统一 `CommitGraphIndex`；[commit_walk_ancestry.rs](../../fractal-git/src/bin/taxis_cmd/commit_walk_ancestry.rs#L202-L240) 按单文件优先、随后 split 链打开，坏链安全回退 ODB。
   - 自包含外部 `.git` 镜像上对系统 Git 生成的 2 层 split chain（总体积 223,648 B，构建 170.29 ms）做 7 轮 release 对照，全量 JSON 一致：`all()` 111.85 → 81.97 ms、`ancestors(@)` 94.47 → 76.85 ms、`HEAD~150 :: HEAD` 100.77 → 35.46 ms、`all() & files(root:fractal-git)` 208.90 → 134.60 ms。
   - 全区验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -j 2 -- -D warnings`、`cargo test --workspace -j 2`（1,839 项）、`npm run test:ts`（84 项）与 `audit-taxis.ps1 -NativeOnly` 均 **PASS**。
   - **Taxis 审计 SHA‑1 复用仍 BLOCKED**：`fractal-git/src/audit_runner/{cai_eval,eval,metrics,mod}.rs` 存在外部未合入改动，本轮保持未触碰。
3. **Auto-Refactor 投影对等修复（语义 100% PASS / 全套测试受环境遗留 journal FAIL）**
   - [oxc-projector.ts](../../auto-refactor/src/core/ast/oxc-projector.ts) 为投射的 `SourceFile` 根定义惰性 `children` getter（仅当 `large-file` 等分区消费者访问 `root.children` 时按物化等价次序浅投射顶层语句，不访问则零分配），同步更正 [analyzer-runner.ts](../../auto-refactor/src/core/scanner/analyzer-runner.ts#L186-L190) 过期注释并保留 `AR_FASTPATH=0` / 增量 `seed` / `requiresSourceFile` / `typescript` 别名。
   - 688 源码文件（`oxc`、单 worker、无缓存、5 轮交替冷 Node 进程，`AR_FASTPATH=0` 对 `1`）全量诊断与文件指标 SHA‑256 完全一致（仅 1 个唯一哈希，3,561 条诊断）：物化中位 13,433.32 ms / 873,508 KiB 对 投影中位 13,252.63 ms / 859,644 KiB；14 项 `bench:operators` 均 **PASS**；`large-file.test.ts` 5/5 **PASS**。全套 `npm test -- --concurrency=2` 为 11/12 套件、2,479/2,481 用例通过（1 跳过），唯一失败为环境既存且已忽略的零字节 `.vscode/workspace-timing.journal` 触发 `no-empty-scripts.test.ts:150`。
4. **WebGames 空间哈希网格冷查询原型（负收益回退 · 回归 PASS）**
   - 在无后台编译干扰下，用 Godot 4.7.2 console 做 7 轮 headless 对比：含内联同余卫兵（`sparse_cold` 中位 103.67–110.06 ms）及 `De Bruijn` CTZ + `_z_valid_mask_by_xy` 查找表（`ultra_sparse_cold` 150.525 ms、`sparse_cold` 98.888 ms、`dense_cold` 59.411 ms）均慢于既有原路径（`ultra_sparse_cold` 106.324 ms、`sparse_cold` 80.033 ms、`dense_cold` 58.325 ms、`hot_2slot` 55.624 ms），原因是 GDScript VM 字节码指令开销高于 C++ `Dictionary.get` 整型探测。
   - 按门槛结论已仅回退 [headless_spatial_hash_grid_3d.gd](../../WebGames/backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd) 的同余筛试验片段（完整保留既有双槽缓存），并在 [test_event_bus2_zero_gc_pipeline.gd](../../WebGames/tests/integration/pipelines/test_event_bus2_zero_gc_pipeline.gd) 保留新增负坐标、`(1,1,0)`/`(-1,-1,0)` 别名碰撞、跨 32 格 Z 范围与重入增删回归用例 `TC-EB2-23`。`test-run.ps1` **1,145/1,145 PASS**（零泄漏）且 `audit-all.ps1 -diff -jobs 2` **18/18 PASS**（0 Error）。
5. **Taxis A2 内核纯化、模块拆分、热路径与 Auto 阶段剖析（PASS）**
   - **纯化与测试迁移**：修复 [reset.rs](../../fractal-git/src/bin/taxis_cmd/reset.rs) 误早退，清理 [workflow_state.rs](../../fractal-git/src/bin/taxis_cmd/workflow_state.rs) 禁用术语；在 [test_native_purification_invariants.rs](../../fractal-git/tests/rust/test_native_purification_invariants.rs) 新增 `bare_git_repo_allows_read_and_data_exchange_but_refuses_writes` 验证只读与 `bundle`/`clone` 数据交换放行、9 类变更拒绝（`[TAXC_REQUIRED]`）及伪造 `.taxis/config` 忽略；将 [test_governance_pipeline.rs](../../fractal-git/tests/rust/test_governance_pipeline.rs) 与 [test_refs.rs](../../fractal-git/tests/rust/test_refs.rs) 共 8 处用例迁移至 `taxis config` 与原生 `.taxis` 克隆仓库。
   - **模块 ELOC 收敛（`718` 个非测试 `.rs` 文件 `>900 ELOC: 0`，最大 `888 ELOC`）**：将 `ignore.rs`、`odb_router.rs`、`daemon_runtime.rs`、`merge.rs`、`commit.rs`、`stage.rs`、`repo_view.rs` 拆分为对应子模块（[ignore_tests.rs](../../fractal-git/crates/fg-index/src/ignore_tests.rs)、[odb_loose_codec.rs](../../fractal-git/crates/fg-storage/src/backends/odb_loose_codec.rs)、[odb_router_lazy_tests.rs](../../fractal-git/crates/fg-storage/src/backends/odb_router_lazy_tests.rs)、[daemon_runtime_helpers.rs](../../fractal-git/src/bin/taxis_cmd/daemon_runtime_helpers.rs)、[daemon_runtime_tests.rs](../../fractal-git/src/bin/taxis_cmd/daemon_runtime_tests.rs)、[merge_clean.rs](../../fractal-git/src/bin/taxis_cmd/merge_clean.rs)、[commit_staging.rs](../../fractal-git/src/bin/taxis_cmd/commit_staging.rs)、[stage_worktree_ops.rs](../../fractal-git/src/bin/taxis_cmd/stage_worktree_ops.rs)、[repo_view_rev.rs](../../fractal-git/src/bin/taxis_cmd/repo_view_rev.rs)、[repo_view_tests.rs](../../fractal-git/src/bin/taxis_cmd/repo_view_tests.rs)）。
   - **502-commit 原生 `.taxis` 与 `.git` 2-layer split 7 轮基准对比（全量 SHA-256 严格一致）**：原生 `.taxis`（`commit-graph` 29,156 B，构建 55.3 ms，事务提交/撤销 43.92 ms / 42.02 ms）`range` 从 62.47 ms 降至 **36.3 ms**（工作树 57.78 ms -> **32.48 ms**）、`files_mod_b` 从 114.44 ms 降至 **86.84 ms**（工作树 108.37 ms -> **79.74 ms**）；`.git` 2-layer split（223,648 B）`all` 98.78 -> **71.65 ms**、`ancestors` 106.0 -> **70.87 ms**、`range` 98.47 -> **32.9 ms**、`files_fg` 189.33 -> **144.42 ms**。
   - **`auto-refactor` 阶段剖析与死桥清理**：单线程冷扫剖析显示 `source-mask + LineFeatureTape` 合计仅占 **1.75%–2.61%**（工作区根 7,022.26 ms 中占 182.99 ms，`auto-refactor` 自身 14,714.26 ms 中占 258.19 ms），远低于 10% 融合门槛故保持独立；移除 [analyzer.ts](../../auto-refactor/src/core/analyzer.ts) 与 [incremental.ts](../../auto-refactor/src/core/diff/incremental.ts) 中确认零消费的内部兼容重导出，保留 `ParserKind: 'typescript'` 与 `AR_FASTPATH=0` 对照锚点。
   - **全量校验**：`fractal-git` release 构建、`cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace`（1,841/1,841 PASS）、`test:ts`（84/84 PASS）、`audit-taxis.ps1 -NativeOnly` 5/5 阶段全过（综合分 **98.08 / CAI 80.7 / CI 下界 97.1**，`diff_moved_150_lines_agent_compact` 优化 24.1%，`flat_indx_5k_zero_copy` 优化 22.0%）；`auto-refactor` 构建、targeted vitest（7/7 PASS）与 `bench:operators`（14/14 算子在基线棘轮内）全部 PASS。
6. **Taxis A3–A4 内核纯化/I-O 收敛与 Auto-Refactor A5 遍历分桶优化（PASS）**
   - **A3.1 Git 互操作 `BIDX`/`BDAT` changed-path Bloom 过滤器**：新增 [commit_graph_bloom.rs](../../fractal-git/crates/fg-storage/src/commit_graph_bloom.rs) 实现与 Git 兼容的 Murmur3-32（`hash_version` 1/2、`[0x00]` 空集与 `[0xff]` 截断哨兵），并在 [commit_graph.rs](../../fractal-git/crates/fg-storage/src/commit_graph.rs)、[commit_graph_chain.rs](../../fractal-git/crates/fg-storage/src/commit_graph_chain.rs)、[maintenance_ops.rs](../../fractal-git/src/bin/taxis_cmd/maintenance_ops.rs)、[revset_graph.rs](../../fractal-git/src/bin/taxis_cmd/view_cmd/revset_graph.rs) 与 [log.rs](../../fractal-git/src/bin/taxis_cmd/log.rs) 接入 `BIDX`/`BDAT` 读写及单亲本阴性剪枝（多亲本归并回退精查）。7 轮 release 对照显示，原生 502-commit `.taxis` `commit-graph` 为 33,199 B、`files_mod_b` 由 113.16 ms 降至 **52.75 ms**（**-53.4%**，工作树 111.93 -> **54.30 ms**，SHA‑256 严格一致）；外部 2 层 `.git` split chain 下 `all() & files(root:fractal-git)` 在写入 `--changed-paths` 后由无图 183.03 ms 降至 **133.71 ms**（**-27.0%**，SHA‑256 一致）。
   - **A3.2 原生容器 `REFS` `SYMR`、`OPLG` v2 与选择性段读取**：在 [refs.rs](../../fractal-git/crates/fg-native/src/sections/refs.rs) 新增尾部 `SYMR` 块原生存储非 `HEAD` 符号引用；在 [container_reader.rs](../../fractal-git/crates/fg-native/src/container_reader.rs) 暴露 `file_len`/`trailer_bytes` 供 [native_refs.rs](../../fractal-git/crates/fg-topology/src/native_refs.rs) 选择性按需解码 `HEAD`/`REFS`/`CONF`；在 [oplog.rs](../../fractal-git/crates/fg-native/src/sections/oplog.rs) 推出带 `head_target` 的 v2 格式及免历史重哈希 `decode_fast`，同步收敛 [container_transaction.rs](../../fractal-git/src/bin/taxis_cmd/container_transaction.rs) 与 [undo.rs](../../fractal-git/src/bin/taxis_cmd/undo.rs)，彻底消除 `CONF` 中 `ophead`/`symref.*` 写入污染。
   - **A4 单 `fsync` 原生提交、`--ids-only` 与守护进程只读 IPC**：[commit.rs](../../fractal-git/src/bin/taxis_cmd/commit.rs) 与 [commit_normal.rs](../../fractal-git/src/bin/taxis_cmd/commit_normal.rs) 在非 linked worktree 原生 `.taxis` 仓库跳过重复 `commit.wal` 预落盘（保留 linked worktree WAL 与 CRC 容器一致性）；[commits.rs](../../fractal-git/src/bin/taxis_cmd/view_cmd/commits.rs) 新增 `--ids-only` 跳过 ODB 提交正文解压并提取共享 `collect_commit_hits`（506 commits 冷进程对比 `--ids-only` 62.75 ms 对全量 57.20 ms，OID 列表 100% 一致）；[ipc.rs](../../fractal-git/crates/fg-transport/src/ipc.rs)、[daemon_runtime.rs](../../fractal-git/src/bin/taxis_cmd/daemon_runtime.rs)、[daemon_runtime_query.rs](../../fractal-git/src/bin/taxis_cmd/daemon_runtime_query.rs) 与 [daemon_cli_bridge.rs](../../fractal-git/src/bin/taxis_cmd/daemon_cli_bridge.rs) 在热会话中缓存 `Arc<CommitGraphIndex>` 并支持 `RevParse`/`ViewCommits` IPC 转发（720 个非测试 `.rs` 文件中 `>900 ELOC: 0`，最大 `888 ELOC`）。
   - **A5 `auto-refactor` 节点桶分派零绑定优化**：在 [traverse.ts](../../auto-refactor/src/core/ast/traverse.ts) 为 `CompiledDispatchGroup` 按 `NodeKind` 与 `functionLike` 预分桶并以 `.call(target, ...)` 消除热路径闭包绑定，结合 [complexity.ts](../../auto-refactor/src/analyzers/complexity.ts)、[simplify.ts](../../auto-refactor/src/analyzers/simplify.ts)、[constants.ts](../../auto-refactor/src/analyzers/constants.ts)、[security.ts](../../auto-refactor/src/analyzers/security.ts) 与 [governance.ts](../../auto-refactor/src/analyzers/governance.ts) 的过滤元数据与零 `...spread` 元组收敛，688 源码文件（无缓存单 worker）冷扫由 13,252.63–13,433.32 ms 降至 **9,237.62 ms**（`AR_FASTPATH=0`）/ **9,326.98 ms**（`AR_FASTPATH=1`），3,571 条问题与 `fileMetrics` SHA‑256 完全一致；`bench:operators` 14/14 全部通过（`ts:grouped-dispatcher-clz32` `17.822 -> 15.348 ms`，-13.9%）；插桩 1,165 文件全量剖析显示 `totalScan` 15,180.08 ms、`streamingTraversal` 10,296.06 ms。
   - **A6 全量校验结果**：`fractal-git` 下 `cargo fmt --check`、`cargo clippy --workspace --all-targets -j 2 -- -D warnings`、`cargo test --workspace -j 2 -- --test-threads=2`（**1,847/1,847 PASS，40 suites**）、`npm --prefix fractal-git run test:ts`（**84/84 PASS**）及 `audit-taxis.ps1 -NativeOnly` 5/5 阶段全过（**Composite 98.06 / 98.1 / CAI 80.3 / CI 下界 97.0**，自举候选综合分 **99.74 / CAI 98.1%**，Checks **1850/1850 PASS**）；`auto-refactor` 下构建、`eslint`（6 个修改文件 0 错误）、targeted vitest（7/7 文件、25/25 用例 PASS）与 `bench:operators`（14/14 PASS）均通过。
