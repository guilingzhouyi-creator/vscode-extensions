# 06. Anthropic Scion 架构对比与基准压测目标规范

> **案卷编号**：`06-anthropic-scion-benchmark-and-parity-spec`
> **核心议题**：客观对比云端集中式架构 **Anthropic Scion** 与本地优先单二进制内核 **Taxis (`fractal-git`)** 的定位差异；明确区分**当前已实现并实测的基准**与**尚未实现的远期压测目标**。

---

## 一、 背景：高并发智能体集群与传统 Git 模型的张力

Anthropic 团队在《Redesigning source control at Anthropic》中分享了其超大规模单体仓在高频 AI 智能体合并与海量 CI 检出下的基础设施挑战：
- 主干合并频率上升至数万次/天级别、历史体积与工作副本压缩体积巨大；
- 海量在线 CI/沙箱检出如果采用传统全量分布式克隆，会带来极高的内网带宽与磁盘 I/O 开销。

Anthropic 因此构建了**云原生集中式版本控制系统 Scion**（依托 `scion-daemon` 节点缓存、区域缓存网、中心服务与 Google Cloud Spanner 原子提交指针），以**放弃离线能力**和**依赖重型云基础设施**为代价换取超大规模在线吞吐。

---

## 二、 Taxis (`fractal-git`) 与 Scion 的客观定位对比

Taxis 与 Scion 面向的是**不同部署边界与基础设施前提**，二者并非同构替代品：

| 维度 | Anthropic Scion | Taxis (`fractal-git`) 当前真实实现 |
| :--- | :--- | :--- |
| **部署形态** | 云端集中式服务集群（依赖 Spanner + 区域缓存 + 远端对象存储） | **本地优先单二进制内核**（纯 Rust 10-crate，零外部数据库或中心服务依赖） |
| **工作区与隔离** | 客户端 `scion-daemon` + 远程流式虚拟文件系统 | 本地 `taxis worktree add <rel> --mode <virtual\|cow\|sparse> --scope <prefix>` 分配 `projections/<wt_id>/{HEAD,index.txi,workflow.txw}` 实现独立头指针、索引区与工作流隔离；支持 `lock`/`unlock`/`remove [-f]`/`prune` 全生命周期与 `WKTR` v2 锁元数据，结合 Path Jail 与黑板路径租约防冲突 |
| **并发与持久化** | 服务端基于 Spanner 的分布式原子指针推进 | 内存态 `InMemoryIndexTree` 无锁组装树、`.taxis/objects/` 内容寻址原子落盘；多进程修改本地 `.taxis/repo.txc` 通过 `ContainerFileLock`（`.taxis/repo.txc.lock`）串行原子提交 |
| **历史与差分算子** | 服务端派生数据引擎 | 内嵌本地算子：CCD v2 负向剪枝（`1 ns`）、256-bit 路径 Bloom（`16 ns`）、SWAR/Myers/Histogram 差分、FastCDC 变长分块、Elias-Fano 压缩 |
| **协议兼容边界** | 专有客户端与服务端协议 | **本地原生 `.taxis/` 布局**（非 `.git/` 目录），在**二进制数据协议层**与 Git 逐字节兼容（57 项对象向量、Packfile v2、Bundle v2、Smart Protocol v2 `fetch`/`push`） |
| **质量门禁** | 独立云端审查平台 Antique | 内嵌本地静态检查（TKCV 词法/结构启发式 + 可选 `audit_engine` AST 规则）、IKCE 静态变异候选与外部执行适配器契约、RFC 8785 + SM3/HMAC-SM3 v1 回执校验 |
| **离线与低磁盘弹性** | 强在线依赖（无离线模式） | 本地完全离线可用；内置 TIPSE 原位解压/打洞与低磁盘分片重打包（`repack --low-disk`） |

---

## 三、 当前已落地并实测的基准 vs. 远期规划目标

为避免将设计愿景与已验证能力混淆，下表严格区分**当前已实现**与**尚未实现**：

### 3.1 已实现并实测的基准
1. **内核微基准棘轮（`taxis bench -m 5 --verify-baseline auto`）**：
   - 包含 `19` 项算子微基准，接入 `baselines/taxis-perf.<profile>.baseline.json` 15% 回归容差检查；
   - Linux `release` 实测：`corrected_commit_date_cutoff_o1 = 1 ns`、`bloom_filter_path_query = 16 ns`、`buffer_pool_thread_local_freelist = 6 ns`、`canonical_tree_diff_streaming = 739 ns`、`myers_diff_swar_tokens = 1.28 µs`、`dag_walker_merge_base_deep_history = 3.44 µs`。
2. **5,000 文件纯原生 `.taxis/` CLI 实测（Linux `/tmp`, `release`）**：
   - `add .`（5k 冷暂存）`157.31 ms`、`commit`（5k 首次）`107.53 ms`、`ls-files` `7.62 ms`、`status` `28.12 ms`、`diff --stat` `25.02 ms`、`commit`（单文件增量）`36.45 ms`、`worktree add --mode virtual` `5.23 ms`。
3. **单串行 E2E 夹具评测（`src/bench/e2e/`）**：
   - 基于 6 文件 / 23 对象（`58 KB`）确定性夹具，对比外部 `git clone` 子进程完整检出与进程内 Taxis Bundle 解析 + 内存稀疏树挂载（详情与口径边界见 [`10-single-threaded-e2e-benchmark-and-progressive-projection.md`](10-single-threaded-e2e-benchmark-and-progressive-projection.md)）。

### 3.2 尚未实现的远期压测目标（规划中，非当前现状）
以下属于后续演进目标，**当前版本尚未实现 `taxis bench --scion-parity` 子命令或对应大规模压测套件**：
- **超大规模虚拟挂载压测**：100,000 文件级代码库的稀疏挂载延迟与内存驻留压测；
- **多进程高并发合入压测**：100 并发智能体持续提交下对 `.taxis/repo.txc.lock` 锁竞争与吞吐的真实端到端压测（注：单机内存 `ThreeWayMerge` 微基准吞吐不等于端到端磁盘持久化并发吞吐，也不等价于 Scion 分布式日均 30,000 次合并基础设施）；
- **10 万提交级深历史路径穿透压测**：真实大规模提交图上的 Bloom 跳过率与端到端 `taxis log -- <path>` 延迟实测；
- **离线恢复与跨节点回执同步压测**：断网多代理提案落盘后恢复同步的端到端压测。
