# 卡拉尔世界引擎 · 全局大魔改架构与数据覆写规范 (Total Conversion Specification)

> [!NOTE]
> **【规范定位与适用级别】**
> 本规范专为 Tier 3（全局大魔改 / Total Conversion / Overhaul）创作者制定。大魔改模组可在完全声明式、零任意脚本执行的沙箱边界内，系统性覆写卡拉尔世界的参数化规则、世界拓扑阻抗、物品原型、战技卡牌、任务事件与本地化文本，并在卸载后原子还原至基线状态。

---

## 一、 大魔改模块化目录拓扑 (`content/`)

全局大魔改模组须在 `pack.json` 中声明 `"tier": "TIER_3_OVERHAUL"`（全转换独立世界观推荐同时设置 `"pack_profile": "TOTAL_CONVERSION"`），并在根目录下组织 `content/` 模块化数据目录：

```text
my_overhaul_mod/
├── pack.json                   # 声明 "tier": "TIER_3_OVERHAUL"
├── assets/                     # 视听媒体资产（遵循 ART_AND_ASSETS_GUIDE.md）
│   └── manifest.json
├── i18n/                       # 本地化语言字典
└── content/                    # 【核心】大魔改数据覆写根目录
    ├── world/                  # 世界区域地图、地理阻抗与探索消耗 (world.schema.json / world_topology.schema.json)
    ├── items/                  # 装备分类、物品原型与数值修正 (items.schema.json)
    ├── skills/                 # 动作动词、战技卡牌原型与消耗 (skills.schema.json)
    ├── rules/                  # 动力学常数、公式系数与规则阈值 (game_rules.schema.json)
    └── entities/               # Schema 与目录规范预留扩展目录（实体原型声明见 entities.schema.json）
```

> **运行时接入现状透明说明**：当前运行时差分覆盖管线直接装载 `content/world/`、`content/items/`、`content/skills/` 与 `content/rules/`；`content/entities/`、`quests`、`event_probability`、`races_catalog`、`narratives_overlay` 与 `copywriting_overlay` 已在 [`../schemas/`](../schemas/) 中冻结完整 Schema 契约，供工具链预检与渐进扩展兼容使用。

---

## 二、 差分覆写语义模型 (Differential Override Semantics)

大魔改配置 JSON 通过 `override_mode` 字段精准控制模组数据与引擎基线配置的合并策略：

```mermaid
flowchart TD
    ModData["MOD 声明数据 (Content JSON)"] --> ModeSelect{"读取 override_mode"}

    ModeSelect -- "MERGE (增量补丁)" --> M1["保留原版基础数据<br/>• 字典字段深度递归更新<br/>• 列表按主键追加新条目"]
    ModeSelect -- "REPLACE_ENTRY (精确替换)" --> M2["保留未指定条目<br/>• 依据唯一主键 (如 canonical_id)<br/>• 完整替换同名条目全部字段"]
    ModeSelect -- "TOTAL_PURGE (全量清洗)" --> M3["清空原版该域注册表<br/>• 仅保留 MOD 显式声明条目<br/>• 构建完全重构的世界观规则"]

    M1 --> Assembly["装配至当前活动会话配置"]
    M2 --> Assembly
    M3 --> Assembly
```

| 覆写模式 | 兼容别名 | 核心合并语义 | 典型适用场景 |
| :--- | :--- | :--- | :--- |
| `MERGE` | `APPEND_MERGE` | 字典深度递归合并；列表按唯一主键追加未存在条目（默认安全模式） | 扩充新武器/战技，或微调部分世界系数 |
| `REPLACE_ENTRY` | - | 按条目唯一主键定位，完全替换匹配条目的全部字段，保留其他原版条目 | 重做特定装备或单个战技动作平衡性 |
| `TOTAL_PURGE` | `FULL_OVERRIDE` | 清空原版对应领域注册表，仅注册本模组声明条目 | 完全架空重构（须提供该域运行所需全部基底字段） |

---

## 三、 核心参数化公式覆写机制

在 `content/rules/` 中可通过参数声明定制卡拉尔战斗与世界法则的量化表现，具体 Schema 约束见 [`../schemas/game_rules.schema.json`](../schemas/game_rules.schema.json)：

### 1. 动能冲击与防护压强参数

$$E_k = \text{energy\_coef} \times \max(m, \text{mass\_floor}) \times \max(v, \text{velocity\_floor})^2$$

$$P_{eff} = k_{mom} \cdot (m \cdot v) + k_{edge} \cdot \text{edge\_sharpness}$$

### 2. 始源魔素相变衰减模型

$$\text{Loss}_{total} = \text{Loss}_{step1}(\text{incantation}) + \text{Loss}_{step2}(\text{distance})$$

其中典型可调系数包含 `incantation_step1_base`（吟唱初始损耗底数）与 `step2_per_meter`（每单位距离耗散率）：

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "override_mode": "MERGE",
  "combat_constants": {
    "kinetic": {
      "energy_coef": 0.65,
      "mass_floor": 0.05,
      "velocity_floor": 0.2
    },
    "defense_multipliers": {
      "block": 0.25,
      "parry": 0.40
    }
  }
}
```

---

## 四、 声明式零脚本安全边界 (Declarative Sandbox)

为防止恶意的公式配置触发代码注入或除零崩溃，引擎在解析 Tier 3 规则包时实施三项硬性安全守卫：

1. **零任意代码执行**：严禁在 JSON 内写入任何动态脚本源码、字节码引用、反射调用或 `eval` 表达式；公式结构由引擎内核固守，模组仅被授权提供**纯数值参数（系数、指数、乘数、阈值）**。
2. **物理量数值界限守护**：
   - 防御减伤乘数须满足 $0.0 \le \text{multiplier} \le 1.0$；
   - 质量下限、速度下限及除数分母必须严格正定（$\ge 0.001$），严禁负数或零除隐患。
3. **打包封装与脱敏编译**：运行 `kalar-mod dev --pack` 或 `kalar-mod pack` 后，Tier 3 `content/` 会经过静态与 Schema 预检，封装为结构化 `.kdat` 段落入 `.kmod` 包，加载期与宿主源码目录物理隔离。

---

## 五、 兼容性保障、回退与卸载原子还原

1. **全量清洗独占冲突裁决**：同一存档通常仅允许激活一个声明 `TOTAL_PURGE` 的 Tier 3 大魔改包；若同时启用多个互斥大魔改包，装配门禁会立即触发 `ERR_MOD_INCOMPATIBLE_CONFLICT` 要求玩家二选一。
2. **缺失键基线安全回退**：在 `MERGE` 模式下，模组未声明的公式子键或常量自动沿用引擎基线数值，确保老版本 MOD 升级兼容不报错。
3. **退出/卸载零残留还原**：当玩家切换存档、禁用模组或返回主网关时，引擎自动原子清理本次会话的所有 Tier 3 覆写层并恢复出厂基线快照，绝不会将大魔改数值泄漏到原版或其他存档中。
