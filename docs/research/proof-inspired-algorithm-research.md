# 从黎曼猜想证明到有限算法的迁移研究

> 调研记录，2026-11-28。来源、固定版本及数学条件见[数学阅读笔记](./alpoge-rh-mathematics.md)。各候选使用有限输入上的独立正确性论证。优先级依据可测的工作量、集成范围和差分验证成本。

## 优先级与投入门槛

| 优先级 | 项目与候选 | 为什么值得测 | 复杂度和适用条件 |
| --- | --- | --- | --- |
| 先测 | WebGames 有界有序格网回放 | 一处查询路径，省重复坐标哈希与空桶探测，当前分发行为可作参考 | 相同整数边界且桶结构稳定。命中 $O(K+B)$，冷路径 $O(V+B)$ |
| 先修并差分 | Auto 三态规则前提掩码 | 严格模式复现内容掩码遗漏 `CMT-HDR-001`。先修这一规则的配置路径，再检查其他规则 | 每个缺失特征是一组位清除。收益来自省分析器执行，宽位集与规则配置都需覆盖 |
| 先测 | Taxis 在读取 blob 前复用同树判断与固定 SHA-1 | 同树提前返回可消除整个 blob 读取阶段。新树可避免缓存查询和 manifest 对同一内容重复哈希 | 根树与基线一致、非 `force`，或已验证的 blob 内容身份。基线并发与哈希域须明确 |
| 按剖析启动 | Taxis 同一解析图上的拓扑序证书 | 复用无环快照产出的序，在小批边变动后少跑 SCC | 已有稳定路径 ID、完整变更边，命中 $O(\lvert\Delta E\rvert)$；解析及回退成本单列 |
| 按剖析启动 | Taxis 语义 ELOC 的单边界 | 改动较大且门槛分支适用时可以省规范化行的正反向匹配 | 可从相同语义行计数得到下界，只有严格跨过阈值才跳过精算 |
| 公共算子候选 | 稀疏有序键的前缀矩 | 可直接计算论文的截点核，支持可解释滑窗频数、加权曲线与离线评分 | 构建 $O(N\log N)$，查询 $O(\log N)$。有序输入构建 $O(N)$，需要重复查询摊销 |

## 直接迁移：截点核、前缀矩与有界在线更新

正键 $n$ 及权值 $w_n$ 排序后，作两个前缀 $P_0(t)=\sum_{n\le t}w_n$ 和 $P_{-1}(t)=\sum_{n\le t}w_n/n$。对任意 $z>0$ 使用 `upper_bound`，直接核与前缀核严格相等。

$$\sum_n w_n(1/n-1/z)_+=P_{-1}(z)-P_0(z)/z.$$

理由是 $n>z$ 的系数为零，$n\le z$ 时拆成两项。$n=z$ 恰为零，含与不含均应一致。对论文的 $v_z$ 整体乘 $a$，可按固定的 $q,d$ 或按位点分类查询。日志中若需任意起点、宽度和三角窗，令 $h\ge0$、$c=s+h$、$e=c+h$，用左闭右开区间上的 $M_j[u,v)=\sum_{u\le n<v}n^jw_n$。

$$\sum_n w_n\max(0,h-|n-c|)=M_1[s,c)-sM_0[s,c)+eM_0[c,e)-M_1[c,e).$$

第二式是独立扩展。用三个 `lower_bound` 和四项前缀差即可查询，允许负权。在当前集合点查询、合并和顺序读等已有路径中，只有业务明确需要这种加权统计时才有用武之地。

- **数据布局。** 有序键、$M_0$ 和 $M_1$ 用连续列存储。离线固定键使用静态前缀，键集合已知且需要点更新时用两棵共用坐标压缩的 Fenwick 树，更新和查询均为 $O(\log N)$。动态无界键需要重建策略或增广平衡树，先测规模再决定。
- **数值契约。** 三角窗的整数中间值用 checked 宽类型，并对输入上界和乘积做审查。TS 超过安全整数范围时用 BigInt 或有证据的限界。单截点结果若用浮点在临界决策附近会有消去误差，参考实现可采用有理数，实际阈值使用保守区间或回退。前缀跨样本缓存必须包含权重和键集合的代际。
- **可用场景。** Taxis 可先在离线审计耗时分位附近做不同窗宽的局部密度展示，Auto 可用于行位置或修复量的诊断热区研究，WebGames 可用于离线帧延迟事件的多尺度平滑。三个入口均需实际需求和成本测量，独立于下面的优先候选。

## WebGames：缓存同一有序查询盒的非空桶

现有 `HeadlessSpatialHashGrid3D` 以 SoA 保存位置和半径，注册把订阅者放入相交查询范围所需的格键，按整数 XYZ 顺序扫描盒子，先按首次 token 去重，再检查 callback 有效性和包含等号的球体相交。负坐标取整、格键哈希碰撞、局部死订阅回收与重入路径都影响可观测行为。[格网实现](../../WebGames/backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd) · [现有集成与 burst 测试](../../WebGames/tests/integration/pipelines/test_event_bus2_zero_gc_pipeline.gd)

- **先实现的最小方案。** 单条有界缓存。键为 `(min_cell, max_cell, bucket_epoch)`，值为原 XYZ 次序上每个非空桶的引用序列。用现有枚举填充并收集目标，命中复用容器且每次读取活的订阅列表和 SoA 字段。保留头次出现、重复哈希别名、callback 校验、距离判定与死 token 顺序。开始可在所有注册、注销和清空上置失效，确认引用生命期后再缩到桶增删。回调交互开始前结束收集，嵌套派发可走原重入路径。
- **证明。** 对固定整数盒、固定桶键集，将原探测流投影到有效桶引用与重复别名。删除一个 key 缺失的探测不会执行 token 分支。其余桶读到同样的当前 token 列表，所以首次遇到 token 的顺序相同，目标与清理顺序逐项一致。记 $V$ 为盒内格数、$K$ 为保留的桶访问数、$B$ 为所有被访问桶的 token 数，冷路径 $O(V+B)$、命中 $O(K+B)$、缓存空间 $O(K)$，限制上界避免巨大查询盒。
- **第二级方案。** 若剖析显示去重仍显著，可把原收集顺序中的 `(token_id, dense_index)` 记录到 packed 数组。索引依赖注册表版本，每次注册、注销或 swap-remove 都使缓存失效，查询时仍重新验证 callable 与相交。第二级需要独立真值对照；第一轮实验只比较桶回放。
- **停损。** 以实际重复边界命中率、冷查询、移动和高 churn 场景的 p95、分配数和桶引用上限判断。密集模式、越界或无有效计划使用原路径。球盒外裁剪看似便宜，却可能改变某 token 的首次出现位置与卡在角落的无效订阅清理，因此现有语义下不能照搬。

## Auto：按必要条件收窄候选规则

Auto 已有 Rust `scan_builtin_preflight` 的融合扫描与归一化行统计，TS `evaluateFilePreflightWithStats` 组合扩展名、路径和内容触发；slice dispatcher 与 grouped dispatcher 已有分组、legacy 位掩码和宽掩码。优先改进的是**哪些规则允许被消去**。已有严格注释测试证明无头文件应产生 `CMT-HDR-001`，文件级 preflight 测试展示无注释文本可清 `comments` 位。用本机编译产物的 `Scanner.runAnalyzers` 对照 `src/no_header.ts`。严格模式下，`export function bare() {}` 在两条路径均报 `CMT-HDR-001` 与 `CMT-DOC-001`。只有 `const value = 1;` 时，正常 preflight 清除 `comments` 位并遗漏 `CMT-HDR-001`，全分析报 `CMT-HDR-001` 警告。空输入两条路径均无注释诊断。复现时在 `resolveConfig({root, commentLevel: 'strict', cacheEnabled: false})` 的返回对象设置 `bypassPreflight: true`，并断言预检掩码为 `0xffffffff`，再读取 `runAnalyzers` 的 `issues`。[Rust 扫描](../../auto-refactor/crates/ops-pattern/src/preflight/mod.rs) · [TS preflight](../../auto-refactor/src/core/scanner/file-preflight-gate.ts) · [触发测试](../../auto-refactor/tests/unit/scanner/file-preflight-gate.test.ts) · [严格模式规则测试](../../auto-refactor/tests/unit/governance/validate-generalized-hygiene.test.ts)

- **有限正确性。** 把规则的排除前提写成有限个触发子句 $C_1,\ldots,C_k$。任何可产生该规则诊断的输入，必须满足至少一个子句的全部特征。只有某项已证缺失时，才清除所有依赖该项的子句位。规则对应的位全空才可跳过。未知特征、缺失型规则、未登记上下文和有意常开的子句保留。由必要条件定义，真实触发的子句与已证缺失集交为空，因此至少保住一位。
- **数据结构。** 复用当前算子扫描输出，新增可判定缺失的位。预生成 `clauses_requiring_feature[feature]` 和规则归并表，按已证缺失做位差。设特征缺失数 $A$、机器字数 $W$，密集最坏 $O(AW)$。字数小可直接 word 位集，扩展到多字时做 31/32、63/64 位边界与 TS/Rust 的同语义映射。优先在现有闭包规则目录上试少数有确定必要条件的内容触发规则，再量化生成和分发开销。
- **验收。** 同路径、同配置、同输入，以全分析执行参考输出，比较规范化诊断、严重度、范围、顺序和行统计。覆盖严格注释、空文件、Unicode、首尾行、语法恢复、旧原生绑定和新规则未分类。现有旁路可用于研究基线。读取 `npm run hotpath-bench` 对应 [脚本](../../auto-refactor/scripts/bench-hot-paths.ts) 的工作负载，记录实际少跑的分析器数量与端到端时间。只验证掩码等价不足以证明规则必要条件绑定正确。

## Taxis：把同树判断移到 blob 读取之前

当前提交路径先固定引用和根树，再展开并读取 blob，最后进入 `materialize_cloned_snapshot`。这里才用审计目标 ref 的基线判断同树。缓存入口会对审计切片重新计算 blob 标识，固定 SHA-1 的 manifest 也会逐切片重新哈希。缓存计算已使用 `compute_object_oid` 的 Git SHA-1 口径，两处可共享同一个可信的结果。优先量化省掉的整树数据遍历和重复哈希，随后再考虑拓扑证书。[调度入口](../../fractal-git/src/bin/taxis_cmd/daemon_scheduler/cycle.rs) · [快照读取](../../fractal-git/src/bin/taxis_cmd/daemon_scheduler/snapshot_clone.rs) · [同树判断](../../fractal-git/src/bin/taxis_cmd/daemon_scheduler/materialize.rs) · [manifest 口径](../../fractal-git/src/audit_runner/cai_eval.rs)

1. **先拆元数据与内容阶段。** 按当前逻辑固定来源提交、同一审计目标 ref、根树和 `force`，从同一锁保护下获取基线及其代际。只有同树判定已成立且检查读取错误行为后才提前返回，确保并发基线更新的一致性。工作区快照、`force`、失配、无法验证元数据与需要保留的错误路径继续读取内容，不把根树相等作为对象库健康性检查的替代。
2. **随后合并固定哈希。** 对同一快照的不可变内容，在一个位置计算 `SHA1(blob-header || bytes)`，向缓存查询及 canonical `path:hex\n` manifest 传递受控的内部标识。若改为利用 ODB 标识，只有当前 ODB 路径已验证内容与标识绑定、对象种类是 blob 且哈希域恰与 manifest 一致时才可省哈希。SHA-256、SM3 或身份不明的回退都重新算固定 SHA-1。路径仍参与文件结果复用。
3. **验收。** 对照已存在的 `force` 和 idle 单测、同树不同来源提交、引用重定向、空树、损坏或缺失对象、完整 manifest 字节与 receipt 字段。对 warm 同树停靠、单文件变化、同 blob 多路径、冷启动分别计 ODB 读次数、字节、SHA-1 次数及每次审计耗时。

## Taxis：完整解析图上的拓扑序证书

Taxis 的 daemon 热缓存和 revset CSR、RoaringBitmap 已存在，避免重做提交 DAG 索引。`OidAuditCache` 已按 blob 与引擎指纹复用逐文件结果，仍重新汇总跨文件依赖环。`fg-gate` 的依赖环分析同时负责解析相对路径、扩展名候选与 `index` 文件。图顶点来自当前快照，不能将未解析 import 字符串当成真实边。[revset 与 SIEVE](../../fractal-git/docs/17-dag-revset-sieve-cache-and-distribution-guide.md) · [快照缓存](../../fractal-git/src/audit_runner/cache.rs) · [依赖环分析](../../fractal-git/crates/fg-gate/src/audit_engine/oxc_ts_experts/cycles.rs) · [审计出口](../../fractal-git/src/audit_runner/eval.rs)

- **一阶实现。** 在上一次完整无环图上生成 `rank[canonical_path_id]`，同时绑定顶点集、解析策略、依赖边快照及完整事实来源。顶点不变且解析变更集能够完整列举时，只检查新增真实边 $u\to v$ 是否仍满足 `rank[u] < rank[v]`。删除边恒保持该关系。若存在环，沿环严格递增会推出 $rank[u]<rank[u]$，矛盾。因此成功可精确产出空的循环诊断。
- **维护。** 证明要求基图中每条边已满足序。候选与解析输入来自同一快照，发布新状态是原子的。新文件、重命名、resolver 优先级改变、无法列举影响边、非单亲或基线本身有环时先回退完整图。失败的检查仅意味着旧序不兼容。例如原序 `0,1`、新增边 `1→0` 可以仍无环。保留完整 SCC 的诊断顺序，不复用签名收据。
- **成本。** 构建与初次验证 $O(V+E)$，已有已解析明确变更时命中 $O(\lvert\Delta E\rvert)$，证书和反向索引有内存成本。若每次仍完整构建或解析图，则先量化只省遍历可赢多少。若路径变化频繁，解析器的反向索引须记录实际查过的有序候选，包括此前不存在、添加后会改变解析的候选。先用现有 [fg-gate 审计用例](../../fractal-git/crates/fg-gate/src/audit_engine/mod.rs) 对照，在真实历史筛选热无环提交、加删边、逆序无环、自环、重命名和解析优先级翻转。

### 第二候选：语义 diff 的单边判据

已有函数定义单文件语义变化量 $D=\max(a,b)-m$，$a,b$ 是两侧的 daemon 语义行数，$m$ 为保序匹配数。由于 $0\le m\le\min(a,b)$，有 $|a-b|\le D\le\max(a,b)$。当前实现先匹配相等前缀，再匹配剩余相等后缀。聚合候选时，对现有口径下同批文件使用 checked 算术，严格复用新增、删除、无法读旧对象和非文本文件语义。这个公式针对 daemon 审计口径。staged 5D、不同语义行口径和未核对的收据字段另行处理。[语义 diff](../../fractal-git/src/bin/taxis_cmd/daemon_scheduler/eloc_diff.rs) · [阈值与诊断](../../fractal-git/crates/fg-algorithms/src/scoring/anti_gaming.rs)

只在门禁判断确有需要、保持现有判定优先级与相同浮点语义且 $L/\max(1,\mathrm{total\_eloc})>0.15$ 时，以 $L$ 证明该拒绝条件不触发。等于、跨阈值以及需要输出精确比例时仍精算。当前审计请求仍传入精确 `changed_eloc`。因此先保留数学推导，后续核实调用链和序列化字段，再比较读对象、行规范化、匹配与完整审计的成本。

## 2026-11-29 改造对齐与落地

已对齐 Taxis 提交 `14a2e05b` 的双锥 generation/CCD revset 剪枝。本次只在独立的调度、扫描预检和空间格网路径落地。Taxis 的共享评分与审计实现同期有其他修改。

| 项目 | 已接入的行为 | 本机验证 |
| --- | --- | --- |
| Auto | 文件预检不再将缺少正向注释信号作为排除注释分析的条件。空内容和 Markdown 仍遵循注释分析器自身的豁免契约。 | 定向 Vitest 26 项通过，TypeScript 类型检查通过。以全掩码为参考，标准及严格模式在 `const value = 1;` 上都报 `CMT-HDR-001`。 |
| WebGames | 64 到 4,096 格的查询盒可在单条计划中记录有序非空桶哈希。桶增删与清理使计划失效，命中后读取当前桶成员并做原精确判定。 | Godot 4.7.2 EventBus 20 项通过。500 次、128 个监听器、9 轮交替计时的中位数：固定盒 192.3 → 57.0 ms，移动盒 154.5 → 95.6 ms。两组均为本机合成场景。 |
| Taxis | 显式提交引用先解析并验证树，再在该引用的审计基线上判定是否同树。同树且无强制审计时省去快照 blob 读取和复制。其他情况走原物化判定。 | 同树与强制审计经调度入口验证。定向调度测试 4 项通过。真实仓库 I/O **NOT RUN**。 |

落地入口：[Auto 预检](../../auto-refactor/src/core/scanner/file-preflight-gate.ts) · [Taxis 调度](../../fractal-git/src/bin/taxis_cmd/daemon_scheduler/cycle.rs) · [WebGames 格网](../../WebGames/backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd)。

## 其他证明结构的小规模迁移

- **二阶矩用于调度。** 若桶负载 $L_i$ 的单位一致且任务恰好分配一次，$\sum_i L_i^2$ 等于未中心化二阶矩。给一个桶追加工作量 $w$，目标增量严格为 $2wL_i+w^2$，对同一 $w>0$ 是选当前最轻的可行桶。Taxis 并行审计或 Auto 的离线批调度可以对比工作量均衡与 locality。最大负载仍看真实耗时，存在依赖、固定分片、并发、缓存局部性或耗时估计偏差时，二阶矩只是排序指标。它不能作为分派全局最优或 p99 的证书。
- **投影下推。** 常规有限维恒等式 $\langle Px,y\rangle=\langle x,P^*y\rangle$ 的工程对应是把依赖关系反向索引到候选源。例如从改变的 resolver 候选路径回查受影响 import，从已否定的必要特征回查可清子句。要求关联边完整、版本一致与查询语义对偶，不等同于把 Kudla seesaw 的数论构造编进内核。
- **数值秩诊断。** Gram 或 QR 的残差可用于离线发现高度相关的指标或测试样本，用来排序和诊断。若选择会影响 correctness，使用完整见证和精确回退。顺序接近奇异时要报告条件数、尺度及残差，避免用浮点行列式当作精确独立性证明。

## 2026-11-28 独立原型验证

从仓库根目录运行 [有限算子的差分与计时脚本](./experiments/rh-transfer-experiments.py) 和 [单截点有理数脚本](./experiments/rh-cutoff-exact-check.py)。两者使用 Python 3 标准库。

Python 标准库独立模型，种子为 `20261128`，计时对每项重复 9 次取中位数，单位为毫秒。两类计时均包含查询结果构建。表中前缀直扫每次检查全部键，按上下界夹取的切片直扫同时作为对照。表中的索引查询与切片直扫约相差 5.2 倍。合成输入包含 150 次查询，这一批次内建索引的开销仍大于节省的查询时间。空间模型固定查询盒，动态分布与 Godot 运行时成本须另测。

| 实验 | 差分范围 | 观测结果 |
| --- | --- | --- |
| 单截点核 | 80 组数据，分数截点、精确落键、端点和空集 | **PASS**，3,480 次有理数精确相等 |
| 二截点纤维归并 | 4 组具有相同素因子的模数对，改变截点与小纤维子集 | **PASS**，144 次有理数精确相等 |
| 三角窗 | 80 组含负权与空集，11,200 个窗口 | **PASS**，5,000 键与 150 查询时，全表扫描 84.627 ms，切片直扫 0.748 ms，索引构建 1.142 ms，索引查询 0.143 ms |
| 拓扑序证书 | 四顶点可含自环的全部有向图，对照独立 Kahn 判环，另检查逆序无环和非法排名 | **PASS**，65,536 张图中没有错误接受 |
| 三态必要条件 | 四特征的全部状态与未知状态补全，另测异构和跨机器字的子句位集 | **PASS**，256 个状态补全均保留真实触发子句 |
| 格网回放 | 500 个含哈希别名、无效订阅、重复 token 与原地变更的格网样本，每样本 4 次比较 | **PASS**，2,000 次有序输出与清理相等。合成盒 729 次探测减到 41 次有桶访问，150 次查询约 16.645 ms 到 1.835 ms，建计划约 0.113 ms |
| Auto 严格注释扫描 | 本机 `dist` 中 Scanner，正常与全分析对照，有效全掩码、无头导出函数、无头常量和空输入 | **FAIL**，确认无头常量样例遗漏 `CMT-HDR-001`；另两条样例的注释诊断相等 |
| Auto 仓库 Vitest | preflight、严格注释、scanner-execution 三组 | **FAIL**，两种启动方式均在 `describe` / `afterEach` 收集阶段失败，执行用例数为 0 |
| 各项目原生优化与真实工作负载 | Rust/TS/GDScript 的集成、原生 p95/p99、分配和缓存命中分布 | **NOT RUN**，本轮为调查与独立实验 |

## 后续验证记录应包含的事实

已将调研索引写入项目向量记忆 `85`，记录标题为 `RH/Dirichlet GRH 工程迁移调研与实证差分`。本机的 OpenViking 长期记忆入口报告未配置。论文的下一处未决阅读见[附录 E 与 Lean 的对应入口](./alpoge-rh-mathematics.md#深入追踪索引与未决输入)。

记录输入分布、调用入口、各阶段工作计数和冷、热、失效三类成本。WebGames 先根据真实整数盒重复率决定是否开工。Auto 先修复严格模式的缺失诊断，再扩充可证明的必要条件。Taxis 先用分段计时比较图解析、SCC、序列化与语义 diff，在测得的主成本上选一项接入。若新增候选未在真实样本上摊销额外维护成本，保留差分证据和现有实现。

## 2026-11-29 续期集成与实证差分

在保留上游 `CMT-HDR-001` 预检修复、`Cycle` 同树基线与首轮有序格网缓存的基础上，本轮主工作区仅接入经独立复审通过的三项纯增量改进；Taxis 无条件 TLS `fg-storage` 计数、`same_tree_io_probe`、未钉住引用的有界局部发现与 `resolved_symbols` 缓存均因热点开销、API 膨胀或并发引用解析语义变化被排除，Auto 其余宽泛预检路由与 `simplify.ts` 子串过滤因存在路径豁免及语法边界反例暂不合入。

<!-- METRICS:IGNORE-HISTORICAL commit=5c6599d7f reason="dated benchmark and test-suite counts" -->
| 项目 | 本轮已合入改动 | 主工作区实测与合成/隔离对照 |
| --- | --- | --- |
| Taxis | [revset 稠密位图范围剪枝](../../fractal-git/crates/fg-algorithms/src/query/revset_graph.rs)与 [DagRange 门控](../../fractal-git/crates/fg-algorithms/src/query/revset_csr.rs)：仅在包含 `DagRange` 时计算时间戳/世代 poset 元数据，并以稠密 `Vec<u64>` 位图评估 `HalfOpenRange` 提前剪枝共享祖先；保留原发现与实时引用解析行为。 | `cargo fmt`、`clippy -j 2 -D warnings`、`fg-algorithms --lib` (`214/214`，`query` `14/14`) **PASS**。本机合成 `CountingDag`（dev 构建，500 次）：`recent..@` 边访问 `4225 -> 2115`、`241.8 -> 31.2 ms`；`mid..@` `3171 -> 2115`、`177.6 -> 118.1 ms`；不相交 `branch_a..branch_b` `1998 -> 1998`、`101.2 -> 36.3 ms`；多种子 `249.1 -> 30.5 ms`。 |
| WebGames | [双槽位 MRU 格网计划与二次去重回放](../../WebGames/backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd)：新增双槽非空桶缓存、`MAX_PLAN_BUCKETS=4096` 溢出前复位防污染、`_membership_epoch` 门控稠密索引回放（重入回退）与 `16..36000` 格准入（含 `R=256`）；[集成测试](../../WebGames/tests/integration/pipelines/test_event_bus2_zero_gc_pipeline.gd)新增 `TC-EB2-21`。 | Godot 4.7.2 `test_runner.gd` **PASS**（`157/157` 套件、`1143/1143` 断言、`EventBus 2.0` `21/21`、0 泄漏）；`audit_gd.py --strict`、`audit_arch_static.py`、`check-gdscript.ps1` **PASS**。本机合成 `bench_runner.gd`：`稀疏(N=16,R=256)` `107,066.38 ops/s` (`1.9 ms`)、`稠密(N=128,R=64)` `23,961.85 ops/s` (`41.7 ms`)；隔离 worktree 9 轮 `grid_ablation.gd`（300 步真值 **PASS**）中位数：固定盒 `198.9 -> 9.2 ms`、双盒交替 `160.8 -> 10.0 ms`、稀疏 `R=256` `288.6 -> 4.6 ms`、冷未命中 `17.3 -> 6.4 ms`。 |
| Auto | [单遍/候选过滤内联检测](../../auto-refactor/src/analyzers/simplify-inlining.ts)：`auditOrphanInlining` 改用单目标早停或候选名集合索引调用点，并推迟 `getText()`/`countEffectiveLines()` 至确认唯一非自递归调用后执行；新增[奇偶校验单测](../../auto-refactor/tests/unit/analyzers/simplify-inlining-parity.test.ts)。 | `prettier`、`eslint`、`npm run build`、Vitest `44/44` 文件（`244/244` 含 `simplify-inlining-parity` `5/5`）、`self-test` (`9/9`)、`gate:redundancy` **PASS**。本机 688 份 `auto-refactor/src/**/*.ts` 对 `HEAD` 实时差分 **PASS**（`12 == 12`，冷 `699.1 -> 205.7 ms`，热 5 轮最优 `595.2 -> 177.2 ms`；隔离 worktree 实测冷 `279.8 -> 167.3 ms`、热 `216.9 -> 159.9 ms`）。 |

## 2026-11-30 空间分配收口与内部兼容别名退役

本轮在不改变对外契约、不新增有损旁路的前提下，针对前序热点补充实测空间/分配收口与调用方核查。空间度量按各运行时原生口径单列（Rust `Vec`/hash capacity 字节估算、Godot `OS.get_static_memory_usage()` 静态内存增量与容器计数、V8 `--expose-gc` `heapUsed` 瞬态/存活增量），不跨运行时混比；同时明确保留或退回的冷路径/高扰动边界。

<!-- METRICS:IGNORE-HISTORICAL commit=5c6599d7f reason="dated benchmark and test-suite counts" -->
| 项目 | 本轮已合入改动与契约边界 | 空间口径、实测数据与回退/极限边界 |
| --- | --- | --- |
| Taxis | [CSR 按需分配与原地反转 CSR](../../fractal-git/crates/fg-algorithms/src/query/revset_csr.rs)：单遍扫描 AST 规划仅按需分配 `parent_offsets`/`raw_parent_oids`、`parent_counts`、反转 CSR 与 `generations`/`ccds`，并在构建 `child_offsets` 时原地复用前缀和计数数组（省去独立 `child_counts`）；仅在无任何符号解析时释放 `oid_to_idx`（[图索引](../../fractal-git/crates/fg-algorithms/src/query/revset_graph.rs)移除不可达的线性回退），保留所有符号查询的 $O(1)$ 查找与实时可变引用解析。 | **Rust capacity 字节口径（$N=10,000$ 合成 DAG，[space 单测](../../fractal-git/crates/fg-algorithms/src/query/revset_opt_tests.rs)）**：同查询对比（旧版布局估算 vs 本轮实测容量）：`all()` 驻留 `1,308,436 -> 540,672 B`（`-58.7%`），已计数暂存缓冲（`raw_parent_oids`+`child_counts`）`580,672 -> 0 B`；`roots() \| merges()` `1,308,436 -> 573,440 B`（`-56.2%`，0 scratch）；`heads()` `1,308,436 -> 730,900 B`（`-44.1%`）；`@` `1,226,088 -> 1,085,440 B`（`-11.5%`，0 scratch）；`recent..@` `1,226,088 -> 1,193,320 B`（`-2.7%`，保留 `oid_to_idx` `544,768 B`）；`DagRange`（`mid::@`）`1,428,436 -> 1,428,436 B`（省 `child_counts` `40,000 B`），无时间戳退回时 `ccds` 释放至 `0 B`（对比 `80,000 B`）。`--release` `query` `15/15`（`0.35s`：`recent..@` 500 次 `63.1 -> 3.6 ms`，`all()`/`@`/`recent..@` 单次 `20.6 / 20.1 / 25.7 ms`）、debug `215/215`、`cargo fmt`、`clippy -j 2 -D warnings` **PASS**。边界：凡含符号的查询仍完整保留 `oid_to_idx`（`544,768 B`），全量 `--workspace` 与 `audit-taxis.ps1` **NOT RUN**。 |
| WebGames | [双槽位失效释放与直写 PackedInt32Array](../../WebGames/backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd)：拓扑失效、退化至 `<= SMALL_LINEAR_THRESHOLD (64)` 与 `> MAX_PLAN_BUCKETS (4096)` 溢出时立即清空 `_plan_*_buckets` 与 `_plan_*_dense_indices`；成员变更时仅清空去重索引并保留桶计划以加速重建；冷路径与重建直接追加到槽位 `PackedInt32Array`，删除 `_recorded_dense_scratch` 中转；`clear()` 重置 `_grid`/`_token_to_dense`/`_called_scratch` 为新 `{}` 以释放 HashMap 槽位。新增 `TC-EB2-22`。 | **Godot `OS.get_static_memory_usage()` 增量口径（隔离实测）**：拓扑失效 `+1239.4 -> +1069.3 KB`（`-170.1 KB`，桶/索引计数 `3323/3358/160/160 -> 0`）；半数注销 `+1116.4 -> +936.1 KB`（`-180.3 KB`）；`clear()` `+86.7 -> +5.4 KB`（`-93.8%`）。主工作区 `test_runner.gd` **PASS**（`157/157` 套件、`1144/1144` 测试、`EventBus 2.0` `22/22`、0 泄漏）；`audit-all.ps1 -Diff` **PASS**（`18/18`，`9.99s`）；`bench_runner.gd`：`稀疏(N=16,R=256)` `118,133.49 ops/s` (`1.7 ms`)、`稠密(N=128,R=64)` `21,886.63 ops/s` (`45.7 ms`)。边界：高并发 `N=128,R=64` 实测较前序 `23,961.85` 略波动，且持续同格高频增删仍受重扫去重限制；仅单向缩容后不跨线释放，直到跌破 `64` 或拓扑变更。 |
| Auto | [原始词法扫描与可复用 scratch trigram](../../auto-refactor/src/core/intelligence/token-entropy.ts)：抽离 `scanCodeTokens` 与 `extractRawCodeTokens`（跳过 `ClassifiedToken` 与 `wiring` 状态分配），`simplify-inlining.ts` 改用 `extractTokenTrigramsInto` 复用 `Map`（[语义向量](../../auto-refactor/src/core/intelligence/semantic-vector.ts)）及 `try/finally` scratch 集合，并先算 `childEloc` 效用代数上界再解析/分词调用方；另在独立变更中经全库调用枚举（仅 2 处测试）退役非公开内部别名 `ScopeGraph.lookup`（[作用域图](../../auto-refactor/src/core/ast/scope-graph.ts)）。保留 exact TS `"t0 t1 t2"` Map 与浮点求和顺序（已拒绝 FNV-1a 哈希替代以防浮点/碰撞漂移）。 | **V8 `--expose-gc` `heapUsed` 增量口径（688 份 `src/**/*.ts`）**：`tokenDiffs = 0`、`issues = 12` 严格一致；主工作区冷跑 `coldMs = 175 ms`、`heapDelta = 27,870.9 KB`、`retainedDelta = 120.1 KB`（隔离对比基线：`42,034 -> 25,991 KB` `-38.2%`、`312 -> 134 KB` `-57.1%`；Neon 复核 `41,005 -> 27,521 KB` 冷 / `37,301 -> 22,330 KB` 热中位 `-40.1%`）。主工作区 `prettier`/`eslint`/`npm run build`、Vitest `50/50` 文件（`295/295` 含 `scope-graph-streaming` `4/4`、`simplify-inlining-parity` `6/6`）、`gate:redundancy`、`self-test` (`9/9`)、`bench:operators` (`14/14`) **PASS**。边界：为保持精确字符串 trigram 语义，`Map` 键值本身仍占主要 V8 瞬态分配；`test-parallel` 与 `gate:rust` 本轮 **NOT RUN**。 |

后续的实仓索引对照、Auto 投影对等和格网冷查询原型见[下一轮算法与架构优化](./next-optimization-roadmap.md)。

## 2026-11-30 全套验证、配对回归与后续收口

<!-- METRICS:IGNORE-HISTORICAL commit=5c6599d7f reason="dated benchmark and test-suite counts" -->
| 项目 | 范围与处置结论 | 实测验证、配对数据与边界说明 |
| --- | --- | --- |
| Taxis | **每切片 SHA-1 复用（仅归档提案与基准，未合入主工作区）**：`compute_object_oid(ObjectKind::Blob, slice.content)` 与 `compute_manifest_sm3_hex`（[CAI 清单](../../fractal-git/src/audit_runner/cai_eval.rs)）对相同切片内容计算完全一致的 `"blob <decimal len>\0" \|\| slice.content` 整 blob SHA-1；因生产接线必改带外部脏改动的 `eval.rs`/`cai_eval.rs`，主工作区未合入 337 行测试原型，仅保留提案（同次遍历按索引配对 `(rel_path, content, blob_oid)`，保留 `len` 与 `HashAlgorithm::Sha1` 失败关闭校验——二者不单独验证顺序——并以 `Oid::to_hex_buf` 栈缓冲省去每项 `String` 分配）。另完成隔离全套 Cargo/审计、实仓 `--release` CLI 当前版本交错计时与主工作区 TS 回归。 | 隔离 `--release` 64×4 KiB（16 轮 AB/BA）：整 blob SHA-1 调用 `128 -> 64`（`-50%`），冷 `1.3379 -> 1.2571 ms`（`-6.0%`），热 `0.2771 -> 0.1557 ms`（`-43.8%`），清单单项 `0.1324 -> 0.0136 ms`（`-89.7%`，含去每项 hex `String` 分配；Neon 复核 `1.5552 -> 1.3310` / `0.2835 -> 0.1653` / `0.1426 -> 0.0243 ms`）。隔离全套 `cargo test --workspace`（`40` 套件 `1835/1835`）与 `audit-taxis.ps1 -NativeOnly`（`5/5`，综合分 `98.05` / CAI `82.1%` / CI 下界 `97.01`）**PASS**（隔离区 `npm run test:ts` 因缺少 `.gitignore` 依赖阻塞）；主工作区补充 `fractal-git` `npm run test:ts` `84/84`（`10.78s`）**PASS**。实仓 `.git`（`2920` 提交、`2` `.pack`、`0` `.bitmap`、`64 MiB` `ShardedSieveCache`）`taxis.exe --release` 当前版本 5 轮交错中位数（无旧版 A/B）：`all() -n 10` `96.17 ms`、`heads() -n 10` `89.25 ms`、`roots() \| merges() -n 15` `92.77 ms`、`ancestors(@) -n 10` `78.47 ms`、`<HEAD~20>..@` `85.04 ms`、`<HEAD~20>::@` `102.91 ms`、`<HEAD~100>::@` `90.27 ms`、`--fileset` 与 `& files(...)` 精确一致（`23 == 23`、`28 == 28`）。 |
| WebGames | **同环境、独立进程轮换配对回归复核（无新增补丁，维持主工作区现行版本）**：[空间哈希网格](../../WebGames/backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd)在零竞争 Godot 4.7.2 console 11 轮独立进程轮换中对照 `prev`（`5748b2f0`）与现行 live `curr`；三个备选方案（`bounded` 固定容量索引循环、`bounded2` 尾部 `.resize`、`part1` 恢复 `_recorded_dense_scratch`）均在热回放或扰动上更慢而被拒绝。 | `curr` 相对 `prev` 无可复现回退，且在 `same_churn`（`332.13 -> 309.11 ms`，`-6.93%`）、`cross_churn`（`92.98 -> 89.51 ms`，`-3.73%`）与 `cold`（`51.89 -> 50.72 ms`，`-2.25%`）更优，`fixed`/`alternating`/`moving4m`/`dense` 在 `+0.14%..+4.01%` 波动；隔离 `test_runner.gd` `157/157` 套件（`1144/1144`，0 泄漏）、300 步随机差分与 `audit_gd.py --strict` **PASS**；隔离 `audit-all.ps1 -Diff -Jobs 2` `17/18` **PASS**（仅 `audit_refactor_metrics.py` 因隔离区缺 `auto-refactor/dist/index.js` 阻断），主工作区补跑 `audit-all.ps1 -Task refactor_metrics` `1/1` **PASS**（`6.33s`，`0` 阻断 / `0 ERROR`；源码明细 `3879 WARN / 578 INFO`、runner `1` 条汇总提示）。 |
| Auto | **私有别名退役 + Rust LUT/已解析 secrets 窄修复与 `compression-bounds` 阈值收口**：退役未导出别名 `policyFromAnalyzers`（[缓存键](../../auto-refactor/src/core/cache-key.ts)）、`areSemanticallyEqual`（[常量治理单测](../../auto-refactor/tests/unit/quality/validate-constant-governance.test.ts)）与 `RustAstAdapter`（[Rust 适配器](../../auto-refactor/src/core/ast/rust-adapter.ts)）；已拒绝过宽的 +110 行 TS fallback，改为在 [Rust preflight LUT](../../auto-refactor/crates/ops-pattern/src/preflight/triggers_core.rs)补全 `match`/`except`/`elif`/`@MEDIA`/`ENTER`/大小写 `LOCK`·`Acquire` 与 `await` 非 ASCII 空白触发，并在 [TS 预检](../../auto-refactor/src/core/scanner/file-preflight-gate.ts)保留 `CMT-HDR-001` 修复与已解析 `secrets` 配置豁免；另将 [压缩下界](../../auto-refactor/src/core/governance/rules/compression-bounds.ts) `c < 128` 改为 `c < SINGLE_CHAR_OPERATOR_LUT.length` 消除 `self-norms` 阻断。 | 主工作区进程内 `-C link-self-contained=yes` + `CARGO_BUILD_JOBS=2` 重建 `npm run build:native` **PASS**（`index.node` `2163.5 KB`）。最终源码复跑全量 `npm test -- --concurrency=2` **FAIL**（`11/12` 套件通过：`validate-stale-dist`/`validate-warm`/`validate-self-audit`/`validate-self-refactor`/`validate-redundancy-governance` 等均 **PASS**；`vitest-unit` `379/380` 文件、`2477/2479` 用例通过、`1` 项既有跳过，`self-norms.test.ts` 已通过，**唯一失败**为 `no-empty-scripts.test.ts:150` 检出保留的已忽略 0 字节运行态文件 `.vscode/workspace-timing.journal`）。定向验证：`eslint`、`npm run build`、`gate:redundancy`、`self-test` (`9/9`)、`bench:operators` (`14/14`，`native:preflight-avx2-ascii-64k` `194.330 ms`) 与 `ops-pattern` `fmt/clippy/test` (`22/22`) **PASS**；隔离全仓 `4748` 份默认/`strict+full` 语料差分均 `miss=0, extra=0`（`compression-bounds.ts` 历史 CRLF 未整文件 `prettier` 重排）。 |
