# 施工细则：演进 06 双模灰度运营编年史萃取与创作者收编闭环 —— 阶段2：编年史客观因果萃取与官方清洗DLC管线实现

> [!NOTE]
> **【施工目标】** 基于引擎现有 [ChronicleLoggerPipeline](../../../../backend/domains/narrative_orchestration/chronicle_logger_pipeline.gd)（`ChronicleEntryDTO` 与 SHA-256 因果指纹日志）构建下游“隐私脱敏清洗 $\to$ 离线剧本编译 $\to$ 无头可通关校验”流水线，从联机世界演进记录中萃取经典势力更迭、经济震荡与高戏剧度叙事节点，稳定沉淀为单机离线编年史扩展包（`GameConfig` Pack）。
> **【授权依据】**：**已获项目负责人/用户明确授权 (Explicit Authorization)**，准予在 `02_长期演进区` 正式立项构建。
> **对应需求源**：让联机世界真实涌现的高戏剧性事件群系经客观去人格化清洗后，转化为单机玩家可离线体验与复演的官方历史剧本资产。

---

## 📌 第一性原理溯源指针
* **承接既有编年史日志原语**：`WebGames` 已落地 `ChronicleLoggerPipeline.log_chronicle_event()` 生成不可逆 `ChronicleEntryDTO`（含 `entry_hash`、`event_id`、`event_title`、`timestamp_utc`、`causal_summary`）。本阶段作为其下游消费者与离线编译器，直接消费标准 `ChronicleEntryDTO` 序列而不破坏既有叙事录制管线。
* **去人格化客观史学**：联机转单机必须彻底剥离账号标识、社交昵称、IP 与自由文本聊天噪声，仅保留地区态势转变、关键抉择因果链、生态/物资波动节点与世界事件起承转合骨架。
* **同构事件底座（`ADV-SIM-002`）**：联机侧采样的因果事件必须与单机世界调度器共享同一套结构化事件原语，防止萃取出的剧本依赖联机专有状态而无法在离线引擎运行。

---

## 📜 一、 `ChronicleLoggerPipeline` 下游三级清洗与编译流水线

```mermaid
flowchart LR
    OnlineMatch["ChronicleEntryDTO 事件流 (已有编年史基座输出)"] --> Extractor["Step 1: 高戏剧度骨架采样器 (势力逆转/生态危机节点)"]
    Extractor --> Scrubber["Step 2: 脱敏与原型化清洗器 (剥离 PII 与社交噪声)"]
    Scrubber --> Rebuilder["Step 3: 离线可播剧本编译器 (生成 GameConfig DLC Pack)"]
    Rebuilder --> HeadlessVerify["Step 4: Stage 1 无头全自动推演与平衡性校验"]
    HeadlessVerify -->|"可推演收敛且无死锁"| DlcCatalog["单机官方编年史剧本库"]
    HeadlessVerify -->|"逻辑死锁或不可解"| Quarantine["退回人工微调或废弃归档"]
```

### 1.1 高戏剧度世界演进筛选指标（Objective Drama Score）

| 筛选维度 | 计算来源 | 目的与物理含义 | 去噪防刷手段 |
| :--- | :--- | :--- | :--- |
| **势力与格局反转熵** | 每百 Tick 区域归属、繁荣度与势力影响力评估差值变化率 | 识别低谷逆袭、多方合纵破局等具备史诗戏剧张力的样本 | 剔除短时掉线/挂机空转造成的伪反转 (`ADV-SIM-002`) |
| **核心资源与契机节点频次** | 关键商路受阻、稀缺材料枯竭与重大奇遇触发计数 | 萃取驱动后续剧情转折的资源压力与博弈因果链 | 合并短窗口内高频重复状态抖动 |
| **玩家交互与事件联动密度** | 玩家关键抉择与世界级连锁事件的关联图谱深度 | 提炼值得单机重演或教学指引的世界事件骨架 | 过滤无实质交互的无效循环样本 |

---

## 🧹 二、 离线剧本重构与世界原型装配

1. **匿名角色与势力原型映射（Archetype Cast Binding）**：清洗器将原始参演角色替换为预设世界观阵营番号与 AI 行为性格模板（例如“保守囤积型”、“探索开拓型”），形成可重玩的单机编年史剧本。
2. **客观环境 Milestone 触发器（Milestone Trigger Graph）**：保留引发历史转折的客观环境与世界条件（如“第 420 Tick 区域寒潮触发物资紧缺事件”），供单机玩家在同一历史起点下尝试不同命运分支。

---

## 📋 三、 阶段验收门禁清单

- [ ] **零隐私泄露脱敏审计**：产出的离线编年史 DLC JSON 包经过全量正则表达式与字段白名单扫描，零包含账号 ID、IP 或原始聊天字符串。
- [ ] **100% 无头可通关复验**：每份从联机萃取的编年史剧本在入库前均须由 Stage 1 无头 AI 对拍至少 3 次并验证无卡死路径（`ADV-SIM-002`）。
- [ ] **确定性剧本格式合规**：生成的剧本包完全符合 [GameConfig 规范](../../../../mod_sdk/docs/SPECIFICATION.md)，无额外脚本代码注入。
