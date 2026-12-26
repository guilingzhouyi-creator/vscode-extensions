# 03. Praxis 团队联调操作手册与交付验收矩阵

> **所属层级**：L6 Praxis 团队交付专层 (`docs/06-praxis-delivery/`)  
> **对应代码真源**：[`praxis-review-client.ts`](../../src/core/praxis/praxis-review-client.ts)、[`semantic-correlation.ts`](../../src/core/praxis/presentation/semantic-correlation.ts)、[`presentation-adapter.ts`](../../src/core/praxis/presentation/presentation-adapter.ts)、[`sliceAuditService.ts`](../../src/core/praxis/sliceAuditService.ts)、[`scripts/test-parallel.ts`](../../scripts/test-parallel.ts)

---

## 1. 快速接入与环境要求

### 1.1 运行时环境契约
- **Node.js 版本**：`>= 20.0.0`
- **模块入口**：CommonJS `dist/api.js`，TypeScript 类型声明 `dist/api.d.ts`
- **Rust N-API 原生算子自动降级**：
  - 若 `crates/*/index.node` 存在，自动启用 Rust 原生加速；
  - 若处于无编译环境的沙箱或轻量容器中，[`native-bridge.ts`](../../src/core/native/native-bridge.ts) 自动无缝降级至 100% 字节等价的纯 TypeScript 算子实现，调用端零感知。

---

## 2. 端到端最佳实践：基于 `createPraxisClient` 的双载荷审查

Praxis 推荐统一使用 [`createPraxisClient`](../../src/core/praxis/praxis-review-client.ts) 进行代码审查，一次调用即可同时获得给 **AI Agent 消费的机器指令** 与给 **人类审查者消费的 UI 诊断卡片**：

```ts
import { createPraxisClient } from 'auto-refactor';

async function executePraxisReview() {
    // 1. 初始化客户端实例（配置根路径、默认多智能体上下文与本地化语言）
    const client = createPraxisClient({
        root: process.cwd(),
        defaultLocale: 'zh-CN',
        defaultCardContext: {
            cardId: 'card-payment-refactor-01',
            cellId: 'cell-checkout',
            agentUid: 'agent-coder-9',
        },
    });

    // 2. 发起全工作区/增量代码审查
    const verdict = await client.reviewWorkspace({
        failOnSeverity: 'warning',
        includeDualFacedPresentation: true,
    });

    console.log(`审查状态: ${verdict.status}`); // 'passed' | 'warning' | 'blocked'

    // 3. 【机器平面消费】直接注入 AI Agent Prompt 上下文
    if (verdict.directivesMarkdown) {
        console.log('=== 供 Agent 消费的 Markdown 指令 ===');
        console.log(verdict.directivesMarkdown);
    }
    if (verdict.cappDirectiveText) {
        console.log('=== 超紧凑 CAPP 单行 DSL ===', verdict.cappDirectiveText);
    }

    // 4. 【表现平面消费】渲染至 IDE WebView 或 PR 审查卡片
    if (verdict.presentationPayload) {
        const { summaryText, cards } = verdict.presentationPayload;
        console.log(`=== 表现层概要: ${summaryText} ===`);
        for (const card of cards) {
            console.log(`[${card.badgeText}] ${card.file}:${card.line} - ${card.title}`);
            console.log(`  修复建议: ${card.remediation}`);
            if (card.correlatedRules && card.correlatedRules.length > 0) {
                console.log(`  🔗 并查集已合并关联规则: ${card.correlatedRules.join(', ')}`);
            }
        }
    }
}
```

---

## 3. 语义重叠聚类拓扑与并查集去重消费规范

在密集代码重构中，一个局部坏味道往往会并发触发 3~4 条相关规则（例如深层嵌套同时触发圈复杂度、卫语句缺失与扁平化建议）。为了消除开发者认知疲劳，聚类拓扑由规则层的单一真源宣告，表现层通过并查集算法聚合并派生消费：

- **真源**：[`overlap-clusters.ts`](../../src/core/rules/overlap-clusters.ts) 声明 <!-- METRICS:BEGIN overlap-cluster-count -->**11 个**<!-- METRICS:END overlap-cluster-count -->语义重叠聚类族，覆盖 <!-- METRICS:BEGIN overlap-member-count -->**23 条**<!-- METRICS:END overlap-member-count -->参与聚类的规则；
- **表现层派生**：[`semantic-correlation.ts`](../../src/core/praxis/presentation/semantic-correlation.ts) 从真源投影出 `SEMANTIC_OVERLAP_GROUPS` 并执行并查集归并，不再自持一份聚类表；
- **门禁看守**：`validate-rules-registry` 断言聚类成员均为已登记规则，且聚类键唯一。

### 3.1 聚类拓扑读取方式

文档不复制成员清单，避免与真源漂移。查看当前声明：

```ts
import { OVERLAP_CLUSTERS, overlapClusterRows } from './core/rules/overlap-clusters';

// 每条记录形如 { key: 'nested-control-flow', members: [...], rationale: '...' }
for (const cluster of OVERLAP_CLUSTERS) {
    console.log(cluster.key, cluster.members.join(', '), '—', cluster.rationale);
}

// 需要按 key 排序的稳定输出（文档表格、差异对账）
const rows = overlapClusterRows();
```

### 3.2 聚类语义的三条不变式

聚类族数**不等于**独立缺陷数。以下语义由 `OVERLAP_CLUSTER_SEMANTICS` 以数据形式宣告，避免三处文档各写一份：

1. **成员可跨族共享**：`GOV-SAN-001` 同属「空壳与消毒」和「凭据与消毒」两族，`ARCH-FAC-001` 同属「门面与抽象」和「冗余封装」两族。并查集正是靠共享成员把这些族桥接成连通分量。
2. **聚合范围限于同一坐标**：仅合并 `file` 与起始行都相同的卡片。跨行聚合会掩盖第二处待修位置，因此不做。
3. **主卡按严重度选举**：`block (4) > warn (3) > info (2) > pass (1)`，其余成员规则写入主卡的 `correlatedRules` 元数据。

### 3.3 并查集算法机制与双端消费规范
1. **坐标匹配与并查集归并**：
   - 针对相同文件与相同起始行（`file` + `line`）的多条诊断卡片；
   - 若卡片规则属于同一重叠族，并查集算法执行 `union(cardA, cardB)`。
2. **主卡选举与元数据保留**：
   - **严重度权重优先级**：`block (4) > warn (3) > info (2) > pass (1)`；
   - 选举集合内严重度最高的卡片作为唯一主卡展示，其余次级规则写入主卡的 `correlatedRules: string[]` 元数据。
3. **双端差异化消费原则**：
   - **UI 呈现端**：仅渲染主卡，在折叠标签中显示「同时关联：X 规则」，界面清晰清爽；
   - **Agent 执行端**：底层仍保留完整的 377 条细粒度规则诊断与 `sourceAgentDirective`，确保 AI 智能体拥有 100% 的准确依据以产出无遗漏的补丁。

---

## 4. 交付验收矩阵与全量自动化门禁

Praxis 交付以 <!-- METRICS:BEGIN test-suite-count -->**12 套**<!-- METRICS:END test-suite-count -->自动化门禁套件（4 个独立编译套件 + 7 套串行守护进程套件 + vitest 单元套件）为刚性验收基线：

| 验收核心域 | 验证命令 / 脚本路径 | 核心断言内容 | 验收标准 |
| :--- | :--- | :--- | :---: |
| **规则完整性与注册一致性** | `npm run validate-rules-registry` | 32 个分析器与 377 条注册规则 100% 覆盖无孤儿规则（全工作区 <!-- METRICS:BEGIN rule-total -->**549 条规则**<!-- METRICS:END rule-total -->） | **PASS** |
| **Praxis 统一 SDK 与双载荷** | `npm run validate-praxis-presentation` | `createPraxisClient` 全工作区、单文件、双载荷与 i18n 汉化 | **PASS** |
| **11 组语义重叠并查集去重** | `npm run validate-dual-faced-presentation` | 验证并查集 `findRoot`/`union` 正确归并，次级规则沉淀到元数据 | **PASS** |
| **毫秒级切片与 Sparse MoE 路由** | `npm run validate-self-slice-audit` | 单切片执行时延 **< 10ms**，分析器绕过率 $\ge 70\%$ | **PASS** |
| **LayerVFS 虚拟分叉与 CAS 存储** | `node --test tests/praxis-vfs.test.ts` | FastCDC 切块、SQLite WAL CAS 去重、Fork `< 3ms`、回滚 `< 1ms` | **PASS** |
| **MCTS 探索树与沙箱投影** | `node --test tests/praxis-mcts.test.ts` | 物理投影受控隔离、UCT 评估与重构锦标赛优胜提拔 | **PASS** |
| **Rust N-API 与纯 TS 字节等价性** | `npm run validate-native-parity` | 6 大原生算子与纯 TS Shim 逐字节等价无漂移 | **PASS** |
| **自研率 CAI 与贝叶斯置信区间** | `npm run validate-autonomy-scorer` | 6 维正交自研率、L1~L5 边界、Jeffreys Beta(0.5, 0.5) 置信下界 | **PASS** |
| **三平面风险融合与共振放大** | `npm run validate-risk-fusion-engine` | $Risk = S^{1.0} \cdot D^{1.2} \cdot H^{0.8}$，双向确认升级 Critical | **PASS** |
| **全量自动化测试套件矩阵** | `npm test` | <!-- METRICS:BEGIN test-suite-count -->**12 套**<!-- METRICS:END test-suite-count -->全量测试套件并行与串行回归验证 | **PASS** |

---

## 5. 关联文档导航

- [01. Praxis 对接架构全景与六大 SPI 契约手册](./01-praxis-architecture-and-spi-contracts.md)
- [02. Praxis 核心治理服务与开发者 SDK 门面手册](./02-praxis-six-governance-services-api.md)
- [04. Praxis-LayerVFS 瞬时工作区对接手册与联调规范](./04-praxis-layervfs-integration-guide.md)
- [06. LayerVFS 虚拟分叉与 MCTS 探索树架构规范](../01-architecture/06-layervfs-virtual-storage-and-mcts.md)
- [praxis-integration-guide.md](../praxis-integration-guide.md)
