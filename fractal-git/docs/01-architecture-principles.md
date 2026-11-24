# 01. 分形 Git 架构原则与五层自相似拓扑规范

> **所属模块**：`fractal-git/docs/`
> **关联真源指针**：[`../../docs/agent-native-system-blueprint.md`](../../docs/agent-native-system-blueprint.md) §六、[`../crates/fg-topology/src/verifier.rs`](../crates/fg-topology/src/verifier.rs)、[`../crates/fg-topology/src/branch_grammar/parse.rs`](../crates/fg-topology/src/branch_grammar/parse.rs)

---

## 1. 概念说明：为何称为“分形（Fractal）”？

在多智能体协作开发中，如果高层主干、部门集成分支、任务卡分支与子智能体探索分支各自采用不兼容的命名和校验逻辑，规则会在层级间漂移。分形 Git 采用**统一的五层引用文法与逐级收敛门禁模型**：

- **自相似收敛方向**：下级分支只能向直接上级收敛（`SubAgent -> Card -> CellMain -> Integration -> System Trunk`），不允许跨层直推受保护主干；
- **时间尺度分层**：
  - **Tier 4 — SubAgent 叶分支**（`cell/<cell>/card/<card>/sub/<agent>`）：短生命周期探索分支，合入父级 Card 或放弃后回收工作树；
  - **Tier 3 — 规范 Card 分支**（`cell/<cell>/card/<card>/main`，或三段门面 `<type>/<cell>/<desc>`）：单张任务卡的父级私有开发分支；
  - **Tier 2 — Cell 集成主线**（`cell/<cell>/main`）：单一业务域/子系统的集成汇聚点；
  - **Tier 1 — 全局集成分支**（`integration` / `refs/fractal/trunk`）：跨 Cell 集成验证点；
  - **Tier 0 — 系统发布主干**（`main` / `master`）：受保护主干，推进需经过人类授权与可验证证据门禁。

> **关于四段旧卡片名**：历史格式 `cell/<cell>/card/<card>` 会与子分支 `cell/<cell>/card/<card>/sub/<agent>` 在路径前缀上产生目录/文件（D/F）冲突，现行解析器（Rust `branch_grammar/parse.rs` 与 TS `ts/cli/branch-parser.ts`）均已**拒绝**四段卡片名，强制使用带 `/main` 尾叶的五段规范形式或三段门面别名。

---

## 2. 核心拓扑隔离律：父级 Card 分支 $\neq$ 部门集成主树

```
┌────────────────────────────────────────────────────────────────────────┐
│   [人类第 2 道关卡·发布准入] Tier 0: System Trunk (main / master)      │
└───────────────────────────────────▲────────────────────────────────────┘
                                    │ (人类提权 + 已验证 v1 回执 / 审计树)
┌───────────────────────────────────┴────────────────────────────────────┐
│   [跨部门集成] Tier 1: Integration Trunk (integration / fractal/trunk) │
└───────────────────────────────────▲────────────────────────────────────┘
                                    │
┌───────────────────────────────────┴────────────────────────────────────┐
│   [人类第 1 道关卡·领域集成] Tier 2: Cell Main (cell/<cell>/main)      │
└───────────────▲───────────────────────────────────────▲────────────────┘
                │                                       │
┌───────────────┴──────────────────────┐ ┌──────────────┴──────────────────────┐
│ Tier 3: Card-A (cell/.../card/a/main)│ │ Tier 3: Card-B (cell/.../card/b/main)│
└──────────────────▲───────────────────┘ └──────────────────▲───────────────────┘
                   │ (仅允许合入直接父级 Card)               │
┌──────────────────┴───────────────────┐ ┌──────────────────┴───────────────────┐
│ Tier 4: SubAgent-A1 (.../sub/a1)     │ │ Tier 4: SubAgent-B1 (.../sub/b1)     │
└──────────────────────────────────────┘ └──────────────────────────────────────┘
```

### 2.1 拓扑合法性断言
在 [`../crates/fg-topology/src/verifier.rs`](../crates/fg-topology/src/verifier.rs) 中执行以下规则：
1. **SubAgent 归属单向封闭律**：SubAgent 仅允许向其直属父级 Card 分支（`refs/fractal/cell/<cellId>/card/<parentCardId>/main`）合入；尝试跨级直推 `CellMain`、`Integration` 或 `System Trunk` 将返回 `FractalError::TopologyBreach`。
2. **平权 Agent 私有互斥**：同一 Cell 内的不同 Card 各自持有独立分支与可选黑板路径租约（`DiskBlackboardStore`），防止并发修改冲突路径。
3. **受保护主干推进门槛**：向 `main` 等受保护主干晋级须经 `taxis promotion`，强制校验签名的质量证据 v1 回执（`.taxis/verify-receipt.json` 或 Sealed Audit Tree）及 HMAC-SM3 `AuthoritySecret` 鉴权。

---

## 3. 原生存储边界与一体两面提交结构

### 3.1 澄清：原生 `.taxis/` 仓库与 Git 的兼容边界
- **本地存储不是 `.git/` 目录**：通过 `taxis init` 或 `taxis clone` 创建的原生仓库仅包含 `.taxis/repo.txc`（TAXC v2 二进制容器，主工作树复用其 `HEAD`/`INDX`/`WKFL`）、`.taxis/objects/`、`.taxis/journal/` 与加密策略库 `.taxis-policy.{txp,seal}`；通过 `taxis worktree add` 派生的链接工作树则将各自私有的 `HEAD`、`index.txi` 与 `workflow.txw` 隔离存放于 `<common_dir>/projections/<wt_id>/`（并受 `WKTR` v2 锁字段与生命周期管理约束）。原生目录**不包含** `.git` 或顶层松散 `HEAD`/`refs/`/`index`/`config`/`hooks/`，不能直接被外部 `git log` 或 VS Code Git 插件当作 `.git/` 仓库打开。
- **数据协议层逐字节兼容 Git**：Taxis 的对象二进制格式（`blob`/`tree`/`commit`/`tag`，57 项向量与系统 `git` 逐字节一致）、Packfile v2、IDX/MIDX、Bundle v2、`CGPH` commit-graph 与 Smart Protocol v2 均严格遵循 Git 协议。与外部 Git 仓库交互通过 `taxis bundle` 或远程 `fetch`/`push` 完成。

### 3.2 提交载荷的一体两面
由规范工作流生成的 Commit 对象正文同时面向人类阅读与程序解析：
- **人类可读层**：结构化中文/英文标题与分区（`[Project]`、`[Why]`、`[Added]`/`[Changed]`/`[Fixed]`、`[Verification]`），经 Git Bundle/Push 同步到外部 Git 仓库后可直接被 `git log` 审阅；
- **机器元数据层（可选尾部 trailer）**：
  ```text
  Praxis-Agent-Meta: {"card_id":"card-101","cell_id":"cell-alpha","agent_uid":"agent-42","quality_score":100.0,"gate_status":"approved","timestamp_ms":1700000000000}
  ```
  解析器按线性扫描提取 Commit 正文尾部的 trailer 行并反序列化 JSON（复杂度随正文长度线性增长）。

---

## 4. Ring 0（提交内核态）与 Ring 1（演化编排层）职责分层及人类治理边界

1. **Ring 0（Taxis 版本控制与提交内核态）**：
   - 负责单向无环分支拓扑、`projections/<wt_id>/` 工作树私有状态隔离、基于索引区快照（`HookContext::staged_blobs`）的零 TOCTOU 审查、TKCV 词法/结构检查、`audit_engine` 静态 AST/密钥熵/有界 Shell 污点扫描、`verify --exec` 进程树隔离以及加密策略下限执行；在缺少外部执行器时显式标注 `unmeasured`，不伪造通过分。
   - 内存态 `InMemoryIndexTree` 支持独立无锁树组装；多进程写入共享 `.taxis/repo.txc` 时通过 `ContainerFileLock`（`.taxis/repo.txc.lock`）串行化原子更新。
2. **Ring 1（`auto-refactor` / Praxis 演化编排层）**：
   - 负责跨文件架构重构、高层语义/轨迹演化与虚拟 `LayerVFS` 预演，通过 `TaxisWorktreeBackend` 投射至 Taxis 工作树并在评估完成后借助 `taxis audit ingest` 将 schema-v1 `AnalysisEvidence` 回流至 `refs/fractal/audit/...` 封印签名，形成「提交不变式护栏 + 轨迹质量演进」互补闭环。
3. **人类第一道关卡（领域集成）**：由领域负责人审阅 Card 合入 `cell/<cell>/main` 的结构影响与跨模块契约。
4. **人类第二道关卡（系统发布）**：由系统负责人审阅完整测试、静态检查与已签名质量回执，授权推进 `main`。
