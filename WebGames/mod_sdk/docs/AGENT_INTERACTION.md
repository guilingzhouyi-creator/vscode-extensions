# 卡拉尔世界引擎 · Agent 交互推演协议与无头评测指南 (Agent Interaction Protocol)

> [!NOTE]
> **【协议定位与目标】**
> 本指南面向外部自动化评测 Agent、自主决策模型及集成工作流，定义卡拉尔世界引擎（`kalar-mod`）的无头流式交互协议（基于 `stdio` 行定界 JSON / NDJSON）、主页 HUD 实时遥测行动空间契约、人类前台独占租约机制及全域统一请求响应信封规范。外部调用方严格作为黑盒协议客户端接入，不依赖也不暴露任何引擎内部实现细节。

---

## 一、 无头推演通道与启动协议 (STDIO NDJSON)

推演通信运行于标准输入输出（`stdio`）通道之上，跨平台且无需外部网络依赖。

### 1. 启动方式与参数契约

```bash
# 统一 CLI 入口（推荐）
python mod_sdk/tools/kalar_mod.py play <mod_dir_1> [mod_dir_2 ...] --interactive --json

# 等价工具模块调用
python mod_sdk/tools/play_mod.py <mod_dir_1> [mod_dir_2 ...] --interactive --json
```

#### 核心参数说明
- `<mod_dirs...>`：一个或多个待联合装配推演的模组物理路径；
- `--interactive`：激活交互式单步会话模式，挂起批处理推演并等待来自 `stdin` 的动作指令；
- `--json`：全程输出纯净单行 NDJSON 数据包，禁用终端彩色装饰与人类可读排版文本；
- `--with-hud`：（可选）开启主页 HUD 去表现化结构化遥测切片流与动态行动空间协议；
- `--race <RACE_ID>`：（可选）指定创角种族（如当前默认启用的 `HUMAN`，完整可用清单以 `capabilities.json` 为准）；
- `--origin <ORIGIN_ID>`：（可选）指定创角身世标识符（见 `capabilities.json` 内置预设或模组自定义出身）；
- `--seed <STRING>`：（可选）指定确定性随机种子，确保同参交互序列严格可复现。

### 2. 编码与防死锁缓冲公理
1. **UTF-8 全程保证**：通道两端必须统一使用 UTF-8 无 BOM 编码。
2. **行定界 JSON（NDJSON）**：每个发往 `stdin` 的请求行与从 `stdout` 读取的响应/观察行严格独占一行文本，以 `\n` 作为定界符。
3. **即时刷新（Immediate Flush）**：双方写入每行完整 JSON 后必须立即显式刷新输出缓冲区（`flush`），禁止管道缓冲滞留造成死锁挂起。

---

## 二、 序章 DAG 观察-行动单步流转时序

```mermaid
sequenceDiagram
    autonumber
    participant Agent as "外部评测 Agent / LLM"
    participant Runtime as "kalar-mod play (无头推演运行时)"

    Agent->>Runtime: 启动进程: kalar-mod play ./my_mod --interactive --json
    Runtime->>Runtime: 1. 静态预检与多包依赖冲突裁决
    Runtime->>Runtime: 2. 创角面板解算与起始 DAG 定位
    Runtime-->>Agent: "第 0 步观察包 (Step 0 Observation)"

    loop 循环推进决策步进
        Agent->>Runtime: "行动指令: {action: choose, choice_id: NODE_EXPLORE}"
        Runtime->>Runtime: 校验分支目标是否位于 available_choices
        alt 分支合法
            Runtime->>Runtime: 结算状态突变并压入历史回溯栈
            Runtime-->>Agent: "最新观察包 (Step N Observation, is_terminal=false)"
        else 分支非法或不存在
            Runtime-->>Agent: "纠偏观察包 (error_code=ERR_INVALID_CHOICE)"
        end
    end

    opt 因果回溯探索
        Agent->>Runtime: "回滚指令: {action: rollback}"
        Runtime-->>Agent: "还原前序观察包 (Step N-1 Observation)"
    end

    Runtime->>Runtime: 抵达 TERMINAL_EXIT 节点或收到 quit
    Runtime-->>Agent: "终态观察包 (is_terminal=true) 与完整战报"
```

---

## 三、 序章交互数据契约

### 1. 观察包结构 (`kalar.mod_sdk.observation.v1`)

详见 Schema [`../schemas/observation.schema.json`](../schemas/observation.schema.json)：

```json
{
  "schema_version": "kalar.mod_sdk.observation.v1",
  "session_id": "sess_8f3a9e21",
  "step_index": 0,
  "current_node_id": "NODE_ENTRY",
  "node_type": "START_ENTRY",
  "narrative_key": "frontier.awakening",
  "text_source": "i18n",
  "hydrated_text": "年轻的冒险者 瓦兰之剑 从边境哨所的石榻上醒来，窗外风雪呼啸。",
  "available_choices": [
    "NODE_STEP_EXPLORE",
    "NODE_STEP_REST"
  ],
  "character_snapshot": {
    "player_name": "瓦兰之剑",
    "race": "HUMAN",
    "origin_id": "IMPERIAL_NOBLE",
    "attributes": {"STR": 4, "CON": 3, "INT": 5, "AGI": 3, "SPR": 3, "VIT": 3},
    "hp": 100,
    "max_hp": 100,
    "gold": 500
  },
  "applied_mutations": [
    {"type": "CharacterCreated"},
    {"type": "LocationAssigned"}
  ],
  "history_depth": 0,
  "is_terminal": false,
  "error_code": null
}
```

### 2. 行动包指令结构 (`kalar.mod_sdk.action.v1`)

详见 Schema [`../schemas/action.schema.json`](../schemas/action.schema.json)，支持三类指令：

| 指令 (`action`) | 附加字段 | 行为语义 | 边界说明 |
| :--- | :--- | :--- | :--- |
| `choose` | `choice_id`（节点 ID 或从 0 起的整数索引） | 沿有向边推进至目标分支节点 | 不在 `available_choices` 中时返回 `ERR_INVALID_CHOICE` |
| `rollback` | 无 | 弹出历史栈顶并还原前序状态快照 | 第 `0` 步调用返回 `ERR_ROLLBACK_EMPTY_STACK` 且状态不变 |
| `quit` | 无 | 主动提前终止推演并立即收敛输出战报 | 用于截断超长测试路径 |

---

## 四、 自动化探索策略与结构化战报 (`playthrough_transcript.v1`)

### 1. 常用外部探索策略
1. **贪心冒烟遍历 (`first`)**：始终选择 `available_choices[0]`，快速校验主路径是否可达终态；
2. **固定种子随机探索**：配合 `--seed` 复现随机分支选择；
3. **基于 `rollback` 的全覆盖遍历**：抵达 `TERMINAL_EXIT` 后按步执行 `rollback` 返回未穷尽分支，验证图内所有有向边可达且零死锁。

### 2. 结构化战报样例与验收度量

```json
{
  "schema_version": "kalar.mod_sdk.playthrough_transcript.v1",
  "status": "COMPLETED",
  "seed": "SEED_TEST_2026",
  "summary": {
    "total_steps": 5,
    "unique_nodes_visited": 5,
    "total_choices_made": 4,
    "rollbacks_performed": 0,
    "unresolved_placeholders_count": 0,
    "errors_encountered": 0
  },
  "verification_assertions": {
    "has_dangling_edges": false,
    "reached_terminal_cleanly": true,
    "all_placeholders_hydrated": true
  }
}
```

- 自动化 CI 验收须同时断言：`status == "COMPLETED"`、`unresolved_placeholders_count == 0`、`reached_terminal_cleanly == true` 且 `errors_encountered == 0`。

---

## 五、 主页 HUD 结构化遥测与动态行动空间协议

除序章 DAG 外，外部 Agent 可消费主页 HUD 发布的去表现化结构化遥测包，并通过隔离逻辑输入通道提交操作，彻底避免与人类键鼠交互发生焦点或输入抢占。

### 1. 人机独占租约与单步交互流

```mermaid
sequenceDiagram
    autonumber
    participant Agent as "外部决策 Agent"
    participant Channel as "逻辑动作上行通道"
    participant Host as "主机世界运行时"
    participant Bus as "伴侣观察总线"

    Host->>Bus: 发布 agent_hud_packet_streamed 快照切片
    Host-->>Agent: 派发标准遥测包 (kalar.mod_sdk.hud_telemetry.v1)

    alt "人类前台正在交互 (is_writable=false)"
        Agent->>Agent: 识别 control_lease.agent_control_mode="READ_ONLY_OBSERVER"
        Agent->>Agent: 挂起写操作，保持纯只读观战态
    else "处于空闲可写窗口 (is_writable=true)"
        Agent->>Channel: 提交动作指令 (kalar.mod_sdk.agent_action.v1)
        Channel->>Host: 校验 sequence_index 与前置条件后执行领域结算
        Host-->>Agent: 返回递增 sequence_index 的最新遥测包
    end
```

### 2. 人类操作独占租约规则（核心红线）
- **优先抢占窗口**：依据引擎权威能力真源，人类前台发生键鼠操作或打开独占模态弹窗（`EXCLUSIVE_MODAL_OPEN`）时，系统自动激活 **`human_preemption_lease_ms = 3000`**（3 秒）独占租约。
- **自动降级只读态**：在租约有效期内，遥测信封 `control_lease.is_writable` 设为 `false`，`agent_control_mode` 切为 `"READ_ONLY_OBSERVER"`，`action_space` 中全部指令的 `is_executable` 设为 `false`（`blocked_reason: "ERR_PREEMPTED_BY_HUMAN"`）。
- **强行提交拦截**：在只读窗口强行上行写动作包将被协议通道硬拦截并返回 `ERR_PREEMPTED_BY_HUMAN`，绝不打断玩家操作。

### 3. 原子遥测数据包 (`kalar.mod_sdk.hud_telemetry.v1`)

详见 Schema [`../schemas/agent_hud_telemetry_packet.schema.json`](../schemas/agent_hud_telemetry_packet.schema.json)：

```json
{
  "envelope": {
    "protocol_version": "1.0.0",
    "packet_id": "pkt_1791806400120_1",
    "sequence_index": 1,
    "timestamp_ms": 1791806400120,
    "domain": "HOME_HUD",
    "is_terminal": false,
    "control_lease": {
      "human_interaction_state": "IDLE",
      "agent_control_mode": "READ_WRITE",
      "active_operator": "IDLE",
      "is_writable": true,
      "preempted_by_human": false
    }
  },
  "observation": {
    "character_identity": { "character_id": "char_001", "character_name": "瓦兰之剑" },
    "physiology_status": { "hp_current": 100.0, "hp_max": 100.0, "ap_current": 10.0, "ap_max": 10.0 },
    "wallet_asset": { "wallet_gold": 500, "unallocated_potential_points": 2 },
    "calendar_environment": { "calendar_days": 1, "day_phase_key": "DAY" },
    "feature_access": { "game_mode": 0, "show_matchmaking": false },
    "active_quests": [],
    "ui_notices": []
  },
  "causal_deltas": [
    {
      "delta_type": "STAT_MUTATION",
      "field_key": "wallet_gold",
      "previous_value": 450,
      "current_value": 500,
      "numeric_delta": 50.0,
      "cause_event": "QUEST_REWARD",
      "initiator": "SYSTEM_TICK_SIMULATION"
    }
  ],
  "action_space": [
    {
      "directive_id": "ALLOCATE_POTENTIAL_STAT",
      "domain": "ASSET",
      "description": "分配未分配潜能点至基础属性",
      "cost_payload": { "potential_points": 1 },
      "preconditions": { "unallocated_points_min": 1 },
      "allowed_parameters": { "stat_target": ["STR", "CON", "INT", "AGI", "SPR", "VIT"] },
      "is_executable": true,
      "blocked_reason": ""
    }
  ]
}
```

### 4. 上行动作指令 (`kalar.mod_sdk.agent_action.v1`) 与 7 大行动空间

详见 Schema [`../schemas/agent_action_packet.schema.json`](../schemas/agent_action_packet.schema.json)。所有可用 `directive_id` 必须匹配当前帧 `action_space` 的授权指令：

| 指令 ID (`directive_id`) | 所属域 | 核心语义 | 代价 (`cost_payload`) | 前置条件 (`preconditions`) | 参数说明 (`params`) |
| :--- | :---: | :--- | :--- | :--- | :--- |
| `ALLOCATE_POTENTIAL_STAT` | `ASSET` | 分配潜能点至角色六维属性 | `{"potential_points": 1}` | `unallocated_points_min >= 1` | `stat_target`: `STR`/`CON`/`INT`/`AGI`/`SPR`/`VIT` |
| `REST_AND_ADVANCE_TIME` | `RETENTION` | 安全宿屋休息推进时相与恢复体能 | `{"ap": 2.0}` | `ap_min >= 2.0` | 无 |
| `CLAIM_QUEST_OBJECTIVE` | `ACTION` | 交付达标任务并领取酬劳 | 无 | `quest_completable == true` | 可选 `quest_id` |
| `INSPECT_INVENTORY_SLOT` | `ASSET` | 查验背包槽位与装备状态 | 无 | 无 | 可选 `slot_index` |
| `TOGGLE_MODE_ADAPTATION` | `META` | 探测/请求切换单机或联机自适应状态 | 无 | 无 | 可选 `target_mode` |
| `MARK_MAIL_READ` | `RETENTION` | 已读邮件并领取附件资源 | 无 | `unread_mail_min >= 1` | 可选 `mail_id` |
| `DISMISS_UI_NOTICE` | `META` | 确认并关闭前台通知提示 | 无 | 无 | 可选 `notice_id` |

### 5. 定长轨迹记忆窗口与紧凑二进制通信选项
- **有界轨迹窗口**：主机在内部以固定 **32 槽位**（背压策略 `DROP_OLDEST`、异步缓冲容量 `128`）记录最近动作与状态迁移，供伴侣侧在故障排查时还原近因轨迹。
- **紧凑二进制线协议选项**：对于高频传输通道，协议支持标准紧凑帧封装（魔数 `0x4B414C52` / `KALR`，协议版本 `1`，单包压缩预算 `<= 256` 字节），减少文本解析开销。

---

## 六、 全域统一请求响应信封 (`dispatch`)

针对 `HOME_HUD`、`ESC_MENU`、`PROLOGUE`、`CHARACTER_CREATION` 四大业务域的跨端控制指令（例如系统菜单存档、查询就绪度、退出至网关或设置应用），外部 Agent 与测试客户端须采用统一强类型请求/响应信封：

- **请求信封 Schema** (`kalar.mod_sdk.client_request_envelope.v1`，见 [`../schemas/client_request_envelope.schema.json`](../schemas/client_request_envelope.schema.json))：必填 `request_id`, `actor_type` (`HUMAN_UI` | `AGENT`), `domain`, `action_type`, `payload`, `client_timestamp_ms`（当 `actor_type == "AGENT"` 时，`lease_nonce` 恒为 `0`）。
- **响应信封 Schema** (`kalar.mod_sdk.unified_response_envelope.v1`，见 [`../schemas/unified_response_envelope.schema.json`](../schemas/unified_response_envelope.schema.json))：返回 `request_id`, `success`, `data`, `error_code`, `error_message`, `causal_delta`, `server_timestamp_ms`。
- **ESC 菜单支持指令清单**：`ESC_GET_MENU_STATE`、`ESC_QUERY_READINESS`、`ESC_SAVE_GAME`、`ESC_EXIT_TO_GATEWAY`、`ESC_QUIT_GAME`、`ESC_APPLY_SETTINGS`（载荷契约见 [`../schemas/esc_menu_action_payload.schema.json`](../schemas/esc_menu_action_payload.schema.json)）。

```bash
# 离线构造并校验统一协议请求信封示例
python mod_sdk/tools/kalar_mod.py dispatch --actor AGENT --domain ESC_MENU --action ESC_QUERY_READINESS --json
```
