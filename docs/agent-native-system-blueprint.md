# 多 Agent 自治演化与审查系统架构设计蓝图 (Agent-Native System Blueprint)

> 本文档为工作区顶层多智能体自治演化与审查体系的权威架构设计蓝图。
> 涵盖 Cell 平权自治体系、一体两面三层拓扑 Diff 差分系统、R1~R5 记忆提纯管线、分形 Git 门禁网络、系统状态大切换与现代化软件工程范式。

---

## 一、 架构愿景与自治演化公理

在软件工程向智能体原生（Agent-Native）深度演进的历史拐点，传统单智能体线式 Prompt 响应模型在复杂大型工程面前迅速面临上下文窗口拥挤、幻觉放大、缺乏状态自愈与无法形成工程级分工协作的根本瓶颈。本蓝图确立了从“辅助编码工具”向“多智能体平权自治演化集群”跃迁的系统级工程底座。

### 1. 五大不可让渡刚性公理

```mermaid
flowchart TD
    A["客观测度公理<br/>(Objective Quantification)"] --- B["平权自治公理<br/>(Cell Egalitarian Autonomy)"]
    B --- C["一体两面公理<br/>(Dual-Faced Topology)"]
    C --- D["记忆纯化公理<br/>(R1~R5 Memory Distillation)"]
    D --- E["分形隔离公理<br/>(Fractal Git Boundary)"]
```

1. **客观求真与零注水公理**：全系统所有度量、评估与自治打分必须建立在纯客观统计数据之上，严禁保底伪造、倍数放大与主观赋分；
2. **Cell 平权自治公理**：系统的基本协作与调度单元为平权 Cell。单 Cell 内部由对等协作实体组成，动态分化，对等制衡；
3. **一体两面公理**：所有核心系统产出（Diff、日志、状态机、报表）一面面向智能体机器解析（高密度结构化数据），一面面向人类开发者透明审阅（直观交互视图）；
4. **记忆阶梯提纯公理**：会话上下文遵循严格的无损折叠、有损提纯与知识泛化阶梯（R1 瞬时 $\to$ R5 跨域图谱），杜绝上下文无界膨胀；
5. **分形工作树隔离公理**：代码改动生命周期与物理工作树严格绑定，门禁逐级守卫，按需瞬时物化，完成即物理回收。

### 2. 智能体自治能力等级定义（L0 ~ L5 演化矩阵）

```mermaid
graph LR
    L0["L0: 工具级<br/>无自主目标"] --> L1["L1: 辅助级<br/>建议/人驱动"]
    L1 --> L2["L2: 任务级<br/>有限闭环完成"]
    L2 --> L3["L3: 自主执行<br/>独立分工监督"]
    L3 --> L4["L4: 自治组织<br/>集群动态协调"]
    L4 --> L5["L5: 自我演化<br/>架构自更新闭环"]
```

| 等级标识 | 等级名称 | 核心定义与行为边界 | 典型系统形态 | 跃迁判定要求 |
| :--- | :--- | :--- | :--- | :--- |
| **L0** | 非 Agent（工具） | 零自主目标，严格响应即时指令，无反馈闭环 | 传统代码补全、聊天对话模型 | 具备目标感知与多步行动能力 |
| **L1** | 辅助智能体 | 能理解复杂任务上下文并提供结构化建议，由人类主导决策与行动 | Copilot 模式交互助手 | 具备自主执行局部工具操作的能力 |
| **L2** | 任务智能体 | 在明确定义的静态边界内自主执行计划并根据测试反馈微调 | 单轮 Coding Agent | 具备多步骤长期规划与故障自愈能力 |
| **L3** | 自主执行智能体 | 独立负责大型复杂模块，自主建立任务拆分、独立测试与回审流程 | 高级软件工程代理（当前阶段） | 具备系统级自组织与长期状态持久化 |
| **L4** | 自治组织智能体 | 多个智能体基于动态拓扑自主建立部门分化、对等审查与仲裁网络 | 多 Cell 自治协同网络（目标架构） | 具备跨组织协调与动态拓扑重组能力 |
| **L5** | 自我演化智能体 | 系统能够自主度量缺陷，自我优化内部算法、规则目录与组织架构 | 假设阶段终极自治软件实体 | 具备全自动安全可控的架构迭代闭环 |

---

## 二、 Cell 平权自治体系与 AgentLoop 身份路由模型

### 1. Cell 的基本定义与平权三位一体

**Cell（计算与自治细胞）** 是系统可调度的基本自治资源单位，类似于生物学中的组织细胞，既具备独立的生命周期状态，又能在统一调度协议下协同运作。

在单 Cell 内部，天然共存三个平权的 **AgentLoop 执行实体**，三者构成闭环制衡：

```mermaid
flowchart TD
    subgraph Cell ["单个自治 Cell (对等协作体)"]
        Builder["1. 构建执行者 (Builder)<br/>负责原子代码编写与局部功能落地"]
        Tester["2. 独立测试者 (Tester)<br/>负责探针隔离、反向破损用例与边界断言"]
        Reviewer["3. 交叉审查者 (Reviewer)<br/>负责架构分层、安全静态分析与对抗性证伪"]

        Builder <-->|"双向审查与测试反馈"| Tester
        Tester <-->|"测试结果与缺陷报告"| Reviewer
        Reviewer <-->|"阻断重构与架构裁定"| Builder
    end
```

### 2. 负载驱动的部门动态分化拓扑

当系统的并发任务规模超出单 Cell 吞吐阈值时，系统依据分形拓扑原则启动**部门动态分化**：
- **构建部门（Builder Department）**：聚焦于高吞吐代码生产与局部原子回审；
- **独立测试部门（Testing Department）**：构建自动化回归矩阵，执行变异测试与压力测试；
- **专业审查部门（Review Department）**：挂接外部权威知识库，执行深度架构一致性、安全性与全量静态分析；
- **决策中枢（L3A Decision Center）**：从单一会话实体升级为意图解读与路线仲裁中枢，分化出秘书处（L3A-C）承担报表提取与协同派发。

```mermaid
flowchart TD
    UserIntent["用户宏观意图"] --> L3A["L3A 决策仲裁中枢"]
    L3A -->|"协同派发与报表整理"| L3AC["L3A-C 决策秘书处"]
    L3A -->|"HTN-B 拓扑任务流"| SharedBus["Cell 间高速共享缓存区 (三层共享总线)"]

    subgraph DepBuild ["专业构建部门"]
        CellB1["Cell-B1 (Builder)"]
        CellB2["Cell-B2 (Builder)"]
    end

    subgraph DepTest ["独立测试部门"]
        CellT1["Cell-T1 (Tester)"]
        CellT2["Cell-T2 (Tester)"]
    end

    subgraph DepRev ["交叉审查部门"]
        CellR1["Cell-R1 (Reviewer)"]
        CellR2["Cell-R2 (Reviewer)"]
    end

    SharedBus --> DepBuild
    SharedBus --> DepTest
    SharedBus --> DepRev
```

### 3. 身份与部门三维一体约束模型

为了杜绝智能体在分化后出现越权行为（如构建智能体私自编写越权测试用例掩盖自身缺陷），系统建立**三维一体身份约束架构**：

```
                ┌────────────────────────────────────────────────────────┐
                │             身份与部门三维一体约束模型                 │
                └───────────────────────────┬────────────────────────────┘
                                            │
        ┌───────────────────────────────────┼───────────────────────────────────┐
        ▼                                   ▼                                   ▼
┌──────────────────┐               ┌──────────────────┐               ┌──────────────────┐
│ 1. 声明式注册系统 │               │ 2. 行为限定系统  │               │ 3. 语义定义系统  │
│ (UID 分配与索引)  │               │ (Path Jail 与拦截│               │ (上下文与专业提示│
│ 全局唯一标识符    │               │ 越权行为即时中断)│               │ 动态精准注入)    │
└──────────────────┘               └──────────────────┘               └──────────────────┘
```

1. **注册系统（Registration System）**：由底层发放全局唯一实体 UID，建立清晰的部门归属索引；
2. **限定系统（Restriction System）**：
   - 注入 **Zero-Intersection Path Jail**（严格隔离读写路径权限）；
   - **越权行为监控（Behavior Guard）**：当构建部门私自修改测试套件，或审查智能体私自修改业务实现时，系统底层旁路守卫立即拦截并中断会话；
3. **定义系统（Definition System）**：对每个身份的行为边界、决策权重与退化路径进行严谨定义，动态注入上下文提示词。

---

## 三、 一体两面三层拓扑 Diff 差分系统

传统基于单行文本的 `git diff` 面对高并发智能体集群时存在巨大语义盲区（无法感知 AST 符号归属、无法向人类直观解释设计意图、无法承载跨 Cell 冲突仲裁）。为此，系统构建**一体两面三层拓扑 Diff 引擎**。

```mermaid
flowchart TD
    subgraph DualFace ["一体两面哲学 (Dual-Faced Presentation)"]
        MachineSide["一面：面向智能体机器解析<br/>- AST 符号级局部特征向量<br/>- 结构化 JSON-RPC / NDJSON<br/>- 行号绝对偏移与依赖流向"]
        HumanSide["一面：面向人类开发者审阅<br/>- 视觉明度语义渐变高亮<br/>- 实体作者署名追踪<br/>- 一键式行级 / 代码块撤销"]
    end

    subgraph ThreeLayer ["三层拓扑架构 (Three-Layer Topology)"]
        L1Diff["Layer 1: 构建执行单元 Diff<br/>局部单点精确改动与原子新建切片"]
        L2Diff["Layer 2: 审查 Cell 域结构化 Diff<br/>关联上下文、引用反查与外部知识库引证"]
        L3Diff["Layer 3: 跨域拓扑冲突仲裁 Diff<br/>偏序集同态合并、Criss-Cross 虚拟基消解"]
    end

    DualFace <--> ThreeLayer
```

### 1. 结构化持久化缓存与崩溃恢复
为了防止大规模 Diff 拼接占用过多内存或突发宕机导致未落盘工作丢失，系统设计**环形持久化暂存系统（Ring Diff Buffer）**：
- **定频快照追加**：对正在进行的 Diff 流按定频节拍写入本地环形日志，避免实时高频小 I/O；
- **无损淘汰与压缩**：对于远离当前窗口的历史 Diff，自动转为轻量二进制压缩流沉淀入 R4 长期归档库；
- **状态通知总线**：当发生 Diff 归档或冲突淘汰时，通过事件总线即时同步 L3A 决策中枢与人类交互端。

---

## 四、 R1 ~ R5 五级记忆提纯管线与知识泛化拓扑

智能体集群在连续开发中产生海量瞬时对话、中间思绪、工具调用输出与测试断言。若直接将全量历史灌入上下文，必将导致注意力稀释与巨额计算成本。系统建立 **R1 ~ R5 五级记忆提纯管线**：

```mermaid
flowchart LR
    R1["R1: 瞬时操作记忆<br/>(高频工具结果/寄存器)"] -->|"折叠中间态摘要"| R2["R2: 任务卡上下文<br/>(任务输入/契约要求)"]
    R2 -->|"单日/周度会话归纳"| R3["R3: 检查点快照<br/>(滑动窗口/断路保护)"]
    R3 -->|"领域经验与反思提取"| R4["R4: 项目专属技能<br/>(自愈规则/错误模式)"]
    R4 -->|"跨域泛化与符号提纯"| R5["R5: 全局认知图谱<br/>(长期技能/系统蓝图)"]
```

### 1. 记忆分层定义与流转契约

| 记忆等级 | 物理载体 | 留存周期 | 提纯算法与工程纪律 | 核心职责 |
| :--- | :--- | :--- | :--- | :--- |
| **`R1`** | 内存环形寄存器 | 秒级 ~ 单步骤 | 工具调用成功后立即擦除多余输出，只保留精确结构化返回值 | 满足极度高频的原子工具调用与单步反馈 |
| **`R2`** | 任务执行卡（Task Card） | 任务生命周期 | 剥离无意义聊天客套，仅保留输入规格、输出目标与边界断言 | 支撑单智能体在特定任务内的连贯注意力 |
| **`R3`** | 会话检查点（Checkpoint） | 工作区会话级 | 滑动窗口紧缩，超出 75% 预算时触发阶梯式脱水，保留关键决策树 | 保证会话可中断、可重启、支持崩溃自愈 |
| **`R4`** | 技能库（`.agents/skills/`） | 项目全生命周期 | 经过真实工程检验的故障排查模式、架构规约与重构手法 | 指导特定领域的专业开发与自动化代码审查 |
| **`R5`** | 知识图谱与顶层蓝图 | 仓库与组织级 | AST 符号依赖图谱、跨项目通用第一性原理、架构设计蓝图 | 驱动跨领域自治协作与模型离线微调语料提纯 |

### 2. 递归压缩阈值与熔断断路器机制
为了防止记忆压缩算法发生无限自我调用导致死锁或语义丢失：
- **递归压缩深度限制**：最大递归压缩轮数设定为阈值（默认 $\le 3$ 轮），超过阈值自动熔断；
- **前缀 KV 缓存保真度**：压缩时优先保留前缀与系统提示词不变，适配 LLM 厂商的服务端 KV 缓存加速机制；
- **敏感信息旁路脱敏**：所有沉淀入 R4/R5 的记忆数据，必须经由静态安全扫描器脱敏（清除 Token、密码、私有路径）。

---

## 五、 会话管理、多模态协议与工程/生产双模切换

### 1. 执行层与决策层解耦会话架构
系统彻底剥离**高频轻量执行体**与**宏观审议决策体**的会话管理机制：
- **执行层智能体**：采用 `进程 PID + 会话 SessionID` 双重物理绑定，无状态纯指令驱动，崩溃时依靠底层中断器瞬时重启；
- **决策层智能体（L3A）**：会话生命周期与人类长周期目标绑定，产出三类严格隔离的日志流：
  1. `对话上下文 JSON`：纯人类意图与最终仲裁结果；
  2. `思维链（CoT）JSON`：包含推理路径、假说演化与证伪分析；
  3. `工具调用结果 JSON`：记录工具调用参数、耗时与质性产出。

### 2. 工程调试模式与生产模式双模切换
系统通过环境标记或配置开关支持双模式平滑切换：

```mermaid
stateDiagram-v2
    [*] --> ProductionMode: 默认启动 (Production Mode)
    ProductionMode --> EngineeringDebug: 检测到 debug_mode.flag / API 开关
    EngineeringDebug --> ProductionMode: 移除标记 / 生产发布部署
```

- **生产模式（Production Mode）**：关闭一切冗余调试跟踪，旁路监控静默运行，工具直接走高效二进制 IPC，保障毫秒级极致性能；
- **工程调试模式（Engineering Debug Mode）**：全量开启 AST 切片追踪、思维链旁路打标、每步状态快照落地与系统提示词使用率统计，为架构迭代与模型训练提供客观数据。

---

## 六、 分形 Git (Taxis) 多层工作树隔离与门禁生命周期

传统中心化 Git 单一工作区在多智能体并发提交时必然面临频繁的代码覆盖、锁争用与脏数据污染。系统落地**分形 Git 多层工作树隔离架构**：

```mermaid
flowchart TD
    MainTrunk["系统唯一主干 (main)"]

    subgraph CellWorktree ["Cell 主工作树分支 (cell/trunk)"]
        CellTrunk["Cell-Trunk 集成分支"]
    end

    subgraph AgentPrivate ["Agent 私有工作树 (agent/private)"]
        AgentBranch["Agent-Worktree 分支 (卡生命周期)"]
    end

    subgraph SubAgentWorktree ["SubAgent 临时工作树 (subagent/transient)"]
        SubBranch["SubAgent 瞬时分支 (任务级，完成即回收)"]
    end

    MainTrunk <==|"Tier 2 终审门禁 (audit-all)"| CellTrunk
    CellTrunk <==|"Tier 1 本地门禁 (pre-commit)"| AgentBranch
    AgentBranch <==|"父级审查与测试断言"| SubBranch
```

### 1. 原生容器存储与五层工作树隔离
1. **原生 `.taxis/` 布局与协议边界**：本地仓库状态收敛于单一 CRC32C 校验的 TAXC v2 二进制容器（`.taxis/repo.txc`，多进程更新经 `ContainerFileLock` 串行原子落盘）与 `.taxis/objects/`，不含 `.git`/`HEAD`/`refs/`/`index`/`config`/`hooks/` 布局文件；与外部 Git 仓库的兼容性严格限定在二进制数据协议层（57 项对象向量、Packfile v2、Bundle v2、Smart Protocol v2）；
2. **五层 D/F 安全分支文法与工作树配额**：严格执行 `main` → `integration` → `cell/<cell>/main` → `cell/<cell>/card/<card>/main` → `.../sub/<agent>`（拒绝四段旧卡片名），配合 `taxis worktree add --mode <virtual|cow|sparse> --scope <prefix>`、Path Jail 与黑板路径租约防冲突；
3. **显式回收与 DAG 留痕**：任务完成后删除临时工作树并执行 `taxis worktree prune` 清理 `WKTR` 登记记录，已提交对象保留于 `.taxis/objects/`。

### 2. 原位存储与磁盘受限自愈引擎 (TIPSE)
在磁盘受限环境中，传统归档解压与仓库打包面临 $S_{\text{archive}} + S_{\text{extracted}}$ 双倍峰值空间耗尽（`ENOSPC`）风险。Taxis 内置原位存储引擎：
1. **离散事件水位预审（SpacePlan）**：在触碰物理磁盘前，基于 `i128` 宽整型仿真计算最低槽位水位，空间不足（默认 100 MiB 余量）提前熔断；
2. **逆向就地截断与前向打洞（In-Place Extraction）**：对 ZIP 执行逆向解压与尾部截断，对 `.tar.gz` 使用平台稀疏文件打洞释放物理块，并配合 `InPlaceJournal` 与 `ArchiveRestorer` 保障中止可恢复；
3. **分片包递进轮转（Pack Slicing）**：`taxis repack --low-disk` 按切片上限（默认 64 MiB）分片打包并校验后即时删除已入包松散对象，降低低磁盘 GC 峰值占用。

### 3. 内核静态检查器、质量证据契约与遥测审计链
1. **TKCV (`KernelAstVerifier`) 与 `audit_engine` 静态检查**：纯内存词法/结构启发式检查（Path Jail、循环堆分配模式、句柄生命周期提示、形参收敛、破坏性删除守卫）与可选多语言 AST 规则集（`oxc_parser` 等），属于规则驱动的确定性静态检查而非形式化定理证明；
2. **IKCE (`KernelCanaryEngine`) 静态诊断与实测分界**：静态生成文本变异候选并拦截恒真断言（`assert!(true)` 等）；实际变异击杀率（默认阈值 $K \ge 60\%$）必须由外部 `MutationRunner` 执行适配器提供真实试验样本，缺失执行证据时显式报告 `unmeasured` 并闭环阻断需要实测的策略；
3. **Jeffreys $\text{Beta}(0.5, 0.5)$ 信用与检疫隔离**：零试验时均值 `0.5` 仅反映先验；触发防作伪违规（`BLOCK_GAMING_DETECTED`）或低于阈值（默认 `0.65`）时将未批准改动保存至 `.taxis/quarantine/` 供复核；
4. **权威回执与诊断遥测链分层**：主干晋级强制校验 RFC 8785 + **SM3 / HMAC-SM3** 签名的 v1 回执（`.taxis/verify-receipt.json` 或 Sealed Audit Tree，需显式 32 字节 `AuthoritySecret`）；`refs/fractal/telemetry/*` 下的 HMAC-SHA1 紧凑 NDJSON（`< 350B`）仅作为历史诊断轨迹（配合 Windows 只读 / Linux 尽力而为 `chattr +a` 防误写），不能替代权威晋级回执。

---

## 七、 复合质量门禁与 27 专家 MoE 条件稀疏路由 (CED)

静态分析引擎如果对所有小步改动都执行数万行全量全规则扫描，会严重阻碍智能体的实时交互节拍。系统采用 **27 专家条件分发（CED）稀疏路由架构**：

```mermaid
flowchart LR
    Diff["代码变更 Diff"] --> Slice["AST 局部特征切片向量<br/>(SliceFeatureVector)"]
    Slice --> Router["MoE 条件稀疏路由器<br/>(CED Router)"]
    Router -->|"动态激活最小充分子集 (绕过率 70%~90%)"| Experts

    subgraph Experts ["27 类专精领域专家子集"]
        E1["TS/JS 现代化专家"]
        E2["Rust 零分配专家"]
        E3["架构分层守卫专家"]
        E4["Shell 跨平台专家"]
        E5["数据架构一致性专家"]
    end

    Experts --> Verdict["一票否决结构化裁定 (PASS / BLOCK)"]
```

### 1. 单源规则全闭包治理
全工作区所有规则严格收口至单源目录（SSOT <!-- METRICS:BEGIN rule-total -->**549 条规则**<!-- METRICS:END rule-total -->）：
- `auto-refactor` 承载 <!-- METRICS:BEGIN rule-auto-refactor -->**377 条规则**<!-- METRICS:END rule-auto-refactor -->（静态重构与 AST 切片守卫）；
- `workspace-timing` 承载 <!-- METRICS:BEGIN rule-workspace-timing -->**49 条规则**<!-- METRICS:END rule-workspace-timing -->（VS Code 扩展分层与崩溃安全）；
- `WebGames` 承载 <!-- METRICS:BEGIN rule-webgames -->**54 条规则**<!-- METRICS:END rule-webgames -->（配置驱动与游戏对象池）；
- 全局基础设施承载 **35 项**基础设施守卫契约（物理卫生八维与脚本同构）；
- **防虚构红线**：严禁在提交信息、注释或审查结论中书写未经 SSOT 登记的虚构规则 ID（`RCFG-RULE-DRIFT`）。

---

## 八、 全工作区统一质量轨迹大盘与紧凑账本体系

为实现多智能体自治演化过程的完整留痕与可审计性，系统建立**紧凑账本与全生命周期质量轨迹大盘**：

```mermaid
flowchart TD
    Run["单个任务运行产出"] --> Ledger["活动轨迹账本 (active-runs.ndjson)"]
    Ledger -->|"窗口满 100 条 / 2MB 上限"| Rollup["周度自动聚合归档 (weekly-summaries/)"]
    Rollup --> Lifetime["全生命周期质量大盘 (lifetime.summary.json)"]
    Lifetime --> Dashboard["前端 / 终端统一可视化全景看板"]
```

1. **紧凑账本（Compact Ledger）**：单条记录严格限制在 350B 以内，滚动窗口固定保留最近 100 次运行，总物理存储预算严格锁死在 2MB 以内；
2. **净收益与投资回报率（Net Yield & QED）**：量化追踪有效逻辑行（$\text{ELOC}$）、圈复杂度下降率（$\Delta\text{CC}$）、质量跃迁（$\Delta Q$）与技术债务净消除，坚决拦截虚假刷分行为（`BLOCK_GAMING_DETECTED`）。

---

## 九、 硬件事件流、多模态输入与前端呈现解耦

为了支撑不同开发者在不同场景下的终端偏好（从轻量极速的 TUI 终端，到沉浸式 Web 仪表盘，再到 VS Code / 桌面端大型开发环境），系统设计**中心化动作收集与多前端解耦协议**：

```mermaid
flowchart TD
    subgraph Inputs ["物理输入捕获"]
        Keyboard["键盘输入 (盲操 / 快捷漫游)"]
        Mouse["鼠标交互 (点击 / 框选 / 拖拽)"]
    end

    Inputs --> Translator["中心化动作翻译引擎<br/>(无状态事件映射)"]

    subgraph Frontends ["多端适配表现层"]
        TUI["终端纯文本交互 (TUI / CLI)"]
        Web["Web 轻量看板 (Browser)"]
        Desktop["桌面沉浸式应用 (Desktop IDE)"]
    end

    Translator --> TUI
    Translator --> Web
    Translator --> Desktop
```

- **输入流统一翻译**：底层仅发射无状态的物理意图事件，禁止与任何特定 UI 控件硬绑定；
- **全键盘盲操支持**：在 TUI 模式下，所有导航、展开、回滚与确认均具备无障碍全键盘操作链路。

---

## 十、 系统状态大切换系统 (State Transition Engine)

系统原生支持在**多 Agent 自治集群态**与**单进程极速开发态**之间无缝切换：

```mermaid
stateDiagram-v2
    MultiAgent: 多 Agent 自治集群态 (Multi-Agent Cluster)
    CodingAgent: 单进程 Coding Agent 态 (Single-Process Focus)

    [*] --> MultiAgent: 默认高并发多任务态
    MultiAgent --> CodingAgent: 任务聚焦切换 (禁用卡区，单会话直连)
    CodingAgent --> MultiAgent: 恢复集群协作态 (交换区数据显式路由)
```

1. **单进程 Coding Agent 态**：当开发者仅需单点对话式微调时，系统退化为单会话直连模式，禁用多 Cell 分发开销，保持极速轻量；
2. **显式数据交换区（Data Exchange Sandbox）**：状态切换时产生的数据暂存于专用内存交换区，退出时安全清理，切回多 Agent 模式时由用户明确确认是否注入上下文，兼具敏捷性与严谨性。

---

## 十一、 附录：核心术语与概念权威定义

1. **Agent（智能体）**：以明确工程目标为驱动、能够感知代码与环境状态、进行独立决策推理、采取原子行动，并基于静态测试与门禁反馈闭环纠正自身的自治软件实体；
2. **Cell（自治细胞）**：系统最基本的资源调度与协作单元，封装了对等制衡的三位一体智能体（构建者、测试者、审查者）；
3. **SSOT（Single Source of Truth, 单一真源）**：全工作区针对特定元数据（如规则目录、文档度量指标、常量字典）设立的唯一权威文件，所有派生数据必须由其确定性生成；
4. **Zero-Intersection Path Jail**：为智能体分配的互不重叠的文件系统读写沙箱边界，从物理层面根除多智能体并发修改时的写入冲突。
