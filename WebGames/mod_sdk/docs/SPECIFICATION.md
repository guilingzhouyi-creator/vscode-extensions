# 卡拉尔世界引擎 · 模组生态核心架构与数据契约规范 (Mod Architecture & Data Contract Specification v1.0)

> [!NOTE]
> **【规范定位与版本】**
> 本规范定义了卡拉尔世界引擎（Kalar World Engine）面向第三方模组开发者与自主推演 Agent 的官方扩展架构与数据契约标准（规范版本：`v1.0`，引擎 API 兼容版本：`1.0.0`）。所有扩展包构建、拓扑依赖裁决、数值预算约束、多包联合装配及沙箱校验均以本规范为准，无需依赖任何引擎内部源码。

---

## 一、 核心第一性原理与架构分层

卡拉尔世界引擎采用**纯声明式数据驱动（Declarative Data-Driven）**与**因果图元（Causal DAG）**解耦架构。第三方模组严格运行于零脚本沙箱中，按能力边界划分为三个自底向上兼容的架构级别（Tier Hierarchy）：

```mermaid
graph TD
    classDef t1 fill:#2d3748,stroke:#4a5568,stroke-width:2px,color:#fff;
    classDef t2 fill:#1a365d,stroke:#2b6cb0,stroke-width:2px,color:#fff;
    classDef t3 fill:#22543d,stroke:#38a169,stroke-width:2px,color:#fff;

    T1["Tier 1: 纯逻辑与剧情命途包 (Logic & Narrative Pack)<br/>• pack.json / routing_rules.json / destinies.json<br/>• dag_graphs/ (因果剧情图元) / i18n/ (本地化文案)"]:::t1
    T2["Tier 2: 视听与艺术资产增强包 (Audiovisual & Assets Pack)<br/>• 包含 Tier 1 全部逻辑能力<br/>• assets/ (PNG, WebP, OGG, WAV, OGV, TTF, OTF, GDShader, GLTF, GLB)<br/>• assets/manifest.json (SHA-256 哈希清单与配额约束)"]:::t2
    T3["Tier 3: 全局大魔改规则包 (Total Conversion & Overhaul Pack)<br/>• 包含 Tier 1 & Tier 2 全部能力<br/>• content/ (items, skills, rules, world, entities 等扩展目录)<br/>• MERGE / REPLACE_ENTRY / TOTAL_PURGE 参数化差分覆写"]:::t3

    T1 --> T2
    T2 --> T3
```

### 1. Tier 1: 纯逻辑与剧情命途包 (`TIER_1_LOGIC`)
- **定位**：轻量级扩展，专注于叙事分流、角色出身背景、因果天赋配平与剧情分支拓扑。
- **物理结构**：由基础核心文件构成，纯 JSON 静态声明，零外置多媒体依赖。
- **分发特性**：体积轻量（通常 `< 100 KB`），支持工作台热重载与无头推演快速验证。

### 2. Tier 2: 视听与艺术资产增强包 (`TIER_2_AUDIOVISUAL`)
- **定位**：在逻辑扩展之上注入自定义视听资源（立绘、场景贴图、UI 音效、背景音乐、`.ogv` 过场视频、字体、纯文本 `.gdshader` 着色器与 `.gltf/.glb` 模型）。
- **物理结构**：Tier 1 结构 + `assets/` 物理目录 + `assets/manifest.json` 资产指纹清单。
- **安全约束**：受路径沙箱保护，仅允许通过 `mod://<pack_id>/assets/...` 虚拟协议寻址，严禁任何可执行二进制或脚本文件。

### 3. Tier 3: 全局大魔改规则包 (`TIER_3_OVERHAUL`)
- **定位**：重构世界观规则、空间探索阻抗、物品原型、战技动作与参数化公式常量。
- **物理结构**：完整 Tier 1/2 体系 + `content/` 模块化目录（详见 [`TOTAL_CONVERSION_SPEC.md`](TOTAL_CONVERSION_SPEC.md)）。
- **合并语义**：支持声明式差分覆写模式（`MERGE`、`REPLACE_ENTRY`、`TOTAL_PURGE`），并在卸载或切回原版存档时由引擎自动恢复基线状态。

---

## 二、 标准扩展包文件布局与发现路径

### 1. 标准目录结构

```text
<pack_id>/
├── pack.json                   # 【必需】MOD 清单元数据、信任档位与依赖拓扑
├── routing_rules.json          # 【序章包必需】创角种族与出身到序章 DAG 的路由映射表
├── destinies.json              # 【推荐/可选】命途身世池、因果天赋对、初始行囊与 UI 策略
├── dag_graphs/                 # 【序章包必需】剧情有向无环图元目录
│   └── DAG_<NAME>.json         # 因果剧情图（单一 START_ENTRY，至少一个 TERMINAL_EXIT）
├── i18n/                       # 【必需】本地化多语言文案字典
│   ├── zh-CN.json              # 简体中文化文案与白名单占位符模板
│   └── en-US.json              # 英文文案（推荐同步提供）
│
├── assets/                     # 【Tier 2/3 可选】受控媒体资产根目录
│   ├── manifest.json           # 【Tier 2/3 必需】多媒体资产清单与 SHA-256 校验指纹
│   ├── media/cutscenes/        # 剧情过场视频 (.ogv)
│   ├── textures/               # 纹理与立绘 (.webp / .png)
│   ├── audio/                  # 背景音与音效 (.ogg / .wav)
│   ├── fonts/                  # 排版字体 (.ttf / .otf)
│   ├── models/                 # 3D 模型资产 (.gltf / .glb)
│   └── shaders/                # 纯文本着色器 (.gdshader)
│
└── content/                    # 【Tier 3 专有】大魔改模块化覆写目录
    ├── world/                  # 地理空间阻抗与区域拓扑
    ├── items/                  # 物品原型与装备数值定义
    ├── skills/                 # 动作动词 (verbs) 与战技卡牌
    ├── rules/                  # 动力学常数、相变系数与参数公式
    └── entities/               # Schema 预留扩展目录（实体原型模板）
```

> 若 `pack.json` 中显式声明 `has_prologue_dag: false`（例如 `SYSTEM_EXTENSION` 纯规则扩展包），可豁免强制序章图要求，具体以 `pack.schema.json` 为准。

### 2. 用户侧发现目录与分发形态
- **外部模组安装目录**（兼容松散目录与标准 `.kmod` 二进制归档包）：
  - 发行端便携扩展目录：`<game_dir>/mods/`、`<game_dir>/mods/narratives/`
  - 用户持久化沙盒目录：`<user_data>/mods/`、`<user_data>/mods/narratives/`
- **发布封装形式**：开发调试期可使用可读 JSON 目录；正式分发推荐通过 `kalar-mod pack` 或 `kalar-mod dev --pack` 编译封装为 `.kmod` 归档包（内部包含编译后元数据段、数据段与媒体资产段及 SHA-256 清单，支持校验防篡改）。

---

## 三、 清单元数据契约 (`pack.json`)

`pack.json` 遵循强类型 Schema [`../schemas/pack.schema.json`](../schemas/pack.schema.json) 定义。

### 1. 字段定义表

| 字段名称 | 类型 | 必需 | 默认值 | 约束与语义说明 |
| :--- | :---: | :---: | :---: | :--- |
| `pack_id` | String | 是 | - | 全局唯一标识符，全小写字母、数字与下划线（正则：`^[a-z0-9_]+$`） |
| `pack_name` | String | 是 | - | 模组人类可读显示名称（1–64 字符） |
| `version` | String | 是 | - | 语义化版本号（SemVer，如 `1.0.0`） |
| `engine_api_version`| String | 是 | `"1.0.0"` | 兼容的目标引擎 API 接口版本（格式 `x.y.z`） |
| `author` | String | 否 | `"Unknown"` | 创作者或研发团队署名 |
| `tier` | String | 否 | `"TIER_1_LOGIC"` | 模组分级：`TIER_1_LOGIC` \| `TIER_2_AUDIOVISUAL` \| `TIER_3_OVERHAUL` |
| `pack_profile` | String | 否 | `"CONTENT_ADDON"` | 架构档位：`OFFICIAL_BASE` \| `CONTENT_ADDON` \| `SYSTEM_EXTENSION` \| `TOTAL_CONVERSION` |
| `priority` | Integer | 否 | `100` | 加载优先级（`0`–`10000`），同拓扑层数值越大越优先生效/后覆写 |
| `dependencies` | Array[String]| 否 | `[]` | 必须前置加载的模组 `pack_id` 列表（不可重复） |
| `incompatible_packs`| Array[String]| 否 | `[]` | 互斥冲突的模组 `pack_id` 黑名单（不可重复） |
| `semantic_tags` | Array[String]| 否 | `[]` | 检索与分类标签（如 `["prologue", "frontier"]`） |
| `is_active` | Boolean | 否 | `true` | 是否启用本模组 |
| `has_prologue_dag` | Boolean | 否 | `true` | 是否包含序章 DAG；`SYSTEM_EXTENSION` 或纯配置扩展可设为 `false` |
| `provided_domains` | Array[String]| 否 | `[]` | 声明注入或扩展的业务领域标识符清单 |
| `is_official` | Boolean | 否 | `false` | 官方发布标记（联机场景必须与 `content_sha256` 及官方清单联合校验） |
| `trust_tier` | String | 否 | `"COMMUNITY"` | 信任签名级别：`OFFICIAL` \| `SIGNED_PARTNER` \| `COMMUNITY` |
| `content_sha256` | String | 否 | - | 规范化包内容的 64 位小写十六进制 SHA-256 摘要（存档防漂移与联机鉴权使用） |
| `publisher_signature`| String | 否 | - | 可选：官方或合作方发布签名载荷 |
| `description` | String | 否 | `""` | 模组简介（最多 1024 字符） |
| `homepage` | String | 否 | `""` | 发布主页、文档或源码仓库 URI |

### 2. 标准规范样例

```json
{
  "pack_id": "mod_valan_origins",
  "pack_name": "瓦兰要塞边境起源包",
  "version": "1.0.0",
  "author": "CommunityCreator",
  "engine_api_version": "1.0.0",
  "tier": "TIER_1_LOGIC",
  "pack_profile": "CONTENT_ADDON",
  "trust_tier": "COMMUNITY",
  "priority": 120,
  "dependencies": [],
  "incompatible_packs": [],
  "semantic_tags": ["prologue", "frontier", "lore_expansion"],
  "has_prologue_dag": true,
  "is_active": true,
  "description": "扩展瓦兰要塞周边的身世背景与专属序章历程。"
}
```

---

## 四、 命途与创角数值预算红线 (`destinies.json`)

`destinies.json` 遵循 [`../schemas/destinies.schema.json`](../schemas/destinies.schema.json)，提供对角色创角面板、因果天赋池与初始行囊套件的受控扩展，须严格满足以下平衡性不变量：

### 1. 前端 UI 受控交互策略 (`ui_capabilities`)
- `origin_selection_mode`：仅限 `["INHERIT", "ALLOW_MANUAL", "FORCE_RANDOM"]`
- `trait_selection_mode`：仅限 `["INHERIT", "ALLOW_MANUAL", "FORCE_RANDOM"]`
- `allow_attribute_reroll`：布尔值，控制是否允许创角属性重掷

### 2. 自定义身世数值预算红线 (`custom_origins`)
- **核心六维属性键**：严格限定为 `STR`, `CON`, `INT`, `AGI`, `SPR`, `VIT`（基础点范围 `[1, 6]`、基准 `3`、总点数预算 `21`）。
- **单维修正红线**：单项出身属性加减严格限制在 `[-2, 3]` 区间。
- **六维净代数和红线**：六项修正的净代数和严格限制在 `[-2, 4]` 区间。
- **初始金币上限**：`initial_gold` 严禁超过 `1000` 金币。
- **引用完整性**：`prologue_dag_id` 与 `starter_kit_id` 必须在当前包或能力清单内置枚举（`capabilities.json`）中真实存在。

### 3. 正负因果天赋守恒公理 (`custom_traits` 与 `paired_presets`)
- 正向天赋：`cost > 0` 且 `type == "POSITIVE"`；负向天赋：`cost < 0` 且 `type == "NEGATIVE"`。
- **配对守恒约束**：自定义天赋必须通过 `paired_presets` 一正一负成对绑定，且净代数和绝对值 `<= 1`：
  $$\left| \text{positive\_cost} + \text{negative\_cost} \right| \le 1$$

### 4. 自定义行囊容量约束 (`custom_starter_kits`)
- 套件内 `initial_items` 物品总件数必须 $\le 10$。
- 每项物品须携带有效权威物品标识符（`canonical_id`，遵循 `KALAR:<MAJOR>:<MINOR>:<NAME>` 命名空间）。

---

## 五、 因果 DAG 剧情拓扑不变量 (`dag_graphs/`)

剧情图（[`../schemas/dag_graph.schema.json`](../schemas/dag_graph.schema.json)）须满足四项刚性图论不变量，预检或加载阶段若不满足将被静态门禁拦截：

1. **单一起始与终结基数公理**：每张图包含且仅包含 `1` 个 `START_ENTRY` 入口节点（入度 `0`），以及至少 `1` 个 `TERMINAL_EXIT` 终态节点（出度 `0`）。
2. **零死锁有向环公理**：图结构必须为严格有向无环图（DAG），通过 Kahn 拓扑排环检查。
3. **前向全连通公理**：从 `START_ENTRY` 出发沿有向边须可到达图中全部节点，禁止孤儿断链节点（`ERR_DAG_ORPHAN_NODE`）。
4. **反向全归宿公理**：图中任意节点须至少存在一条通往 `TERMINAL_EXIT` 的有向路径，禁止死胡同节点（`ERR_DAG_UNREACHABLE_TERMINAL`）。
5. **安全状态突变白名单 (`mutations_on_complete`)**：
   - `CharacterCreated`：角色档案与六维属性装配就绪
   - `LocationAssigned`：初始地理空间坐标与场景指派完毕
   - `EquipmentGranted`：初始装备与行囊配给入包
   - `DialogueReady`：引导 NPC 对话就绪
   - `PrologueCompleted`：序章主线完结，流转至开放世界主舞台

---

## 六、 多包拓扑装配与冲突裁决公理

当用户同时启用多个 MOD 时，引擎按依赖关系执行确定性装配与冲突裁决：

```mermaid
flowchart TD
    Scan["1. 扫描已启用 MOD 清单 (pack.json)"] --> BuildGraph["2. 构建依赖有向图 G(V, E)"]
    BuildGraph --> CalcDegree["3. 计算各包入度 in_degree[V]"]
    CalcDegree --> QueueInit["4. 入度为 0 的包按 priority 降序入队"]
    QueueInit --> Loop{"队列是否非空?"}
    Loop -- "是" --> PopNode["出队装配并递减下游依赖包入度"]
    PopNode --> Loop
    Loop -- "否" --> CheckDone{"已装配包数 == 总激活包数?"}
    CheckDone -- "是" --> AssemblyDone["5. 按序完成多包联合装配"]
    CheckDone -- "否" --> AbortCycle["阻断启动: 存在依赖环路"]
```

### 联合装配五项核心规则
1. **唯一主键防撞车 (`ERR_MOD_DUPLICATE_ID_CONFLICT`)**：跨包不得声明重名的 `pack_id`、`origin_id`、`trait_id` 或 `kit_id`。
2. **互斥黑名单阻断 (`ERR_MOD_INCOMPATIBLE_CONFLICT`)**：任意激活包 `incompatible_packs` 命中彼此即阻断并报错。
3. **UI 策略互斥裁决 (`ERR_MOD_UI_POLICY_CONFLICT`)**：`ALLOW_MANUAL` 与 `FORCE_RANDOM` 不可共存；`INHERIT` 自动顺应显式声明策略。
4. **条目追加与高优先覆盖**：非冲突 `custom_origins`/`custom_traits`/`custom_starter_kits` 按装配序追加注册；`routing_rules.json` 按 `priority` 由高到低优先匹配。
5. **联机隔离边界（重要）**：社区模组默认面向本地单机/无头推演自由组合；进入联机定制会话前，包清单必须满足官方签名/摘要一致性校验（`content_sha256`、`trust_tier` 及零可执行脚本沙箱边界），不可信包将被自动隔离降级，不污染联机权威世界状态。

---

## 七、 静态门禁与自愈诊断错误码全景字典

命令行校验器（`kalar-mod check` / `kalar-mod cook --check`）及运行时预检门禁统一返回结构化诊断对象（包含 `code`/`error_code`、`message`、`field_path`、`entity_id`、`fix_suggestion`），完整受控错误码见下表（与 `capabilities.json` 保持完全同步）：

| 错误代码 (Error Code) | 归属模块 | 触发条件 | 自愈修复指引 |
| :--- | :--- | :--- | :--- |
| `ERR_MOD_DIR_NOT_FOUND` | 包管理 | 指定的 MOD 根路径不存在 | 核对目标目录路径拼写 |
| `ERR_FILE_MISSING` | 文件基座 | 缺少必备骨架文件（如 `pack.json`） | 运行 `kalar-mod init` 比对缺失文件并补齐 |
| `ERR_JSON_INVALID` | 文件基座 | JSON 语法损坏或非 UTF-8 编码 | 修正语法并保存为无 BOM UTF-8 |
| `ERR_MANIFEST_NOT_OBJECT` | pack.json | 根节点非 JSON 对象 `{}` | 确保顶层结构为 JSON Object |
| `ERR_MANIFEST_FIELD_MISSING` | pack.json | 缺少 `pack_id`、`pack_name`、`version` 等必需字段 | 参照 `pack.schema.json` 补齐必需字段 |
| `ERR_MANIFEST_FIELD_TYPE` | pack.json | 字段类型或正则格式不匹配（如 `priority` 非整数） | 按 Schema 类型规范修正字段值 |
| `ERR_ROUTING_EMPTY` | 路由映射 | `routing_rules.json` 无有效匹配规则 | 添加至少一条有效路由匹配项 |
| `ERR_ROUTING_TARGET_MISSING` | 路由映射 | 路由规则缺少目标 `dag_id` 字段 | 为路由条目补充目标图元 ID |
| `ERR_ROUTING_TARGET_UNKNOWN` | 路由映射 | 引用的目标 DAG 标识格式无效或未声明 | 对照 `dag_graphs/` 检查目标 `dag_id` |
| `ERR_ROUTING_TARGET_NOT_FOUND`| 路由映射 | 目标 DAG 文件在物理目录中不存在 | 在 `dag_graphs/` 下补齐对应 JSON 文件 |
| `ERR_DAG_DIR_MISSING` | 因果 DAG | 缺失 `dag_graphs/` 目录 | 创建目录并放入合法图元文件 |
| `ERR_DAG_NO_FILES` | 因果 DAG | `dag_graphs/` 未包含任何 `.json` 图元 | 至少声明 1 个有效序章图元文件 |
| `ERR_DAG_NO_NODES` | 因果 DAG | 图元 `nodes` 对象为空 | 添加 `START_ENTRY` 与 `TERMINAL_EXIT` 节点 |
| `ERR_DAG_ENTRY_COUNT` | 因果 DAG | `START_ENTRY` 节点数不等于 `1` | 保留且仅保留 `1` 个入口节点 |
| `ERR_DAG_TERMINAL_COUNT` | 因果 DAG | 缺少 `TERMINAL_EXIT` 终态节点 | 至少添加 `1` 个终态退出节点 |
| `ERR_DAG_DANGLING_EDGE` | 因果 DAG | 有向边连接了未在 `nodes` 声明的节点 | 修正边的起点与终点 ID |
| `ERR_DAG_MISSING_PREREQUISITE`| 因果 DAG | `required_prerequisites` 引用不存在的前置节点 | 补充节点或修正前置引用列表 |
| `ERR_DAG_CYCLE` | 因果 DAG | 检测到有向环路 | 移除成环边以恢复严格无环拓扑 |
| `ERR_DAG_ORPHAN_NODE` | 因果 DAG | 存在从入口不可达的孤儿节点 | 补齐上游有向边或删除冗余节点 |
| `ERR_DAG_UNREACHABLE_TERMINAL`| 因果 DAG | 存在无法抵达任何 `TERMINAL_EXIT` 的死胡同节点 | 为该节点补齐通向终态的出边 |
| `ERR_DAG_NODE_TEXT_MISSING` | 因果 DAG | 节点既无 `narrative_key` 也无 `inline_text` | 补充 i18n 文案键或内联文案 |
| `ERR_I18N_DIR_MISSING` | 本地化 | 缺失 `i18n/` 目录 | 创建 `i18n/` 目录并放置字典文件 |
| `ERR_I18N_EMPTY` | 本地化 | `i18n/` 下无有效翻译条目 | 至少提供包含键值对的 `zh-CN.json` |
| `ERR_I18N_MISSING_KEY` | 本地化 | 字典缺少 DAG 引用的 `narrative_key` | 在所有启用语言包补齐对应键值 |
| `ERR_UNKNOWN_PLACEHOLDER` | 本地化 | 文本含非白名单占位符宏 | 替换为 `capabilities.json` 支持的占位符 |
| `ERR_DESTINY_NOT_OBJECT` | 命途数值 | `destinies.json` 根节点非 JSON 对象 | 确保顶层结构为 JSON Object |
| `ERR_DESTINY_INVALID_UI_MODE` | 命途数值 | `ui_capabilities` 模式枚举非法 | 仅使用 `INHERIT` / `ALLOW_MANUAL` / `FORCE_RANDOM` |
| `ERR_DESTINY_STAT_BUDGET_EXCEEDED`| 命途数值 | 六维单维超出 `[-2, 3]` 或净和超出 `[-2, 4]` | 配平正负属性修正使之落入预算区间 |
| `ERR_DESTINY_GOLD_CAP_EXCEEDED` | 命途数值 | `initial_gold` 超过 `1000` | 将初始金币调整至 `[0, 1000]` |
| `ERR_DESTINY_CAUSALITY_IMBALANCE` | 命途数值 | 正负天赋符号矛盾或配对净和绝对值 `> 1` | 调整天赋正负点数，满足守恒公理 |
| `ERR_DESTINY_KIT_INVALID` | 命途数值 | 行囊物品总件数 `> 10` 或 `canonical_id` 为空 | 精简数量上限至 10 并填写合法 `KALAR:*` ID |
| `ERR_DESTINY_UNKNOWN_DAG_REF` | 命途数值 | 身世引用的 `prologue_dag_id` 不存在 | 核对当前包与内置 DAG ID 清单 |
| `ERR_DESTINY_UNKNOWN_KIT_REF` | 命途数值 | 身世引用的 `starter_kit_id` 不存在 | 核对当前包与内置套件 ID 清单 |
| `ERR_DESTINY_UNKNOWN_ATTRIBUTE_KEY`| 命途数值 | 属性加成包含非法键名 | 仅使用 `STR`, `CON`, `INT`, `AGI`, `SPR`, `VIT` |
| `ERR_DESTINY_DUPLICATE_ORIGIN_ID` | 命途数值 | 同包 `custom_origins` 存在重复 `origin_id` | 为每个自定义身世分配唯一 ID |
| `ERR_MOD_DUPLICATE_ID_CONFLICT` | 多包合并 | 跨包主键 ID 冲突 | 为实体 ID 追加模组专属前缀 |
| `ERR_MOD_INCOMPATIBLE_CONFLICT` | 多包合并 | 命中互斥模组清单 | 禁用互斥包之一 |
| `ERR_MOD_UI_POLICY_CONFLICT` | 多包合并 | `ALLOW_MANUAL` 与 `FORCE_RANDOM` 策略冲突 | 协调或设置为 `INHERIT` |
| `ERR_PREEMPTED_BY_HUMAN` | 运行时协议 | 人类前台操作抢占窗口内 Agent 发射了写指令 | 切回只读观察直至 `is_writable == true` |
| `ERR_INVALID_ESC_ACTION` | 运行时协议 | `ESC_MENU` 域提交了未定义指令 | 对照 `unified_protocol_capabilities` 修正动作名 |
| `ERR_GATEWAY_NOT_BOUND` | 运行时协议 | 会话网关尚未完成绑定即调用状态接口 | 先完成会话激活或世界进入流程 |
| `ERR_SAVE_GUARD_BLOCKED` | 存档护栏 | 非法运行模式或未校验快照触发写保护 | 检查当前模式及存档兼容校验结果 |
| `ERR_INVALID_ENVELOPE` | 运行时协议 | 通用请求信封结构或必填字段校验失败 | 参照 `client_request_envelope.schema.json` 补全信封 |
