# 卡拉尔世界引擎 · 伴侣观察总线广播协议与黑匣子现场转储规范 (Companion Protocol)

> [!NOTE]
> **【规范定位与第一性原理】**
> 本规范面向伴侣智能体开发者与模组调试工具作者，定义卡拉尔世界引擎的**非侵入式只读观察总线**、**本地回环跨进程 IPC 接口 (`kalar.companion.ipc.v1`)** 以及**黑匣子故障自愈转储契约**。所有交互严格限定在只读事件订阅、受控 IPC 方法与标准错误现场快照之间，完全隔离并隐藏引擎内部源码与私有内存布局。

---

## 一、 伴侣系统架构与四大不变量

伴侣观察端与游戏主循环运行在严格隔离的单向广播边界上：

```mermaid
flowchart TD
    subgraph HostEngine["引擎核心主循环 (黑盒权威运行时)"]
        Input["玩家输入 / Agent 动作"] --> Kernel["世界与剧情状态机结算"]
        Kernel --> EventEmit["只读事件广播发射"]
        Kernel --> Render["表现层更新"]
    end

    subgraph CompanionBus["非侵入式伴侣观察通道"]
        Dispatch["异步非阻塞分发"]
        RingBuf["定长有界环形历史队列 (默认 32 槽位)"]
    end

    subgraph CompanionSide["外部伴侣智能体 (Companion Agent)"]
        Observer["剧情伴读 / 决策辅助 / 状态解读"]
    end

    subgraph BlackboxEngine["黑匣子防御与诊断转储"]
        Trap["异常隔离守卫"]
        Dump["诊断快照落盘 (Diagnostic Dump)"]
    end

    EventEmit -->|"单向只读广播"| Dispatch
    Dispatch --> RingBuf
    RingBuf --> Observer
    Kernel -.->|"模组/逻辑异常捕获"| Trap
    Trap --> Dump
    RingBuf -.->|"附带最近因果足迹"| Dump
```

### 核心不变量约束
1. **非侵入只读公理**：伴侣观察者对主引擎仅持有单向只读视角；伴侣侧的任何处理延迟、异常崩溃或进程中断，绝不阻塞主引擎帧率或污染逻辑时钟。
2. **故障零闪退隔离公理**：当第三方模组触发缺键、非法占位符、拓扑断裂或配置越界异常时，黑匣子守卫会就地拦截异常、输出结构化诊断报告并安全回退至前序稳定状态，防止整进程强退。
3. **定长内存不变量**：历史事件追踪固定使用有界环形缓冲区（默认容量 **32 条**，上限不超过 **64 条**），以恒定空间复杂度覆盖最旧记录，避免长时运行下的内存膨胀。
4. **人类独占租约边界**：在主机交互场景下，人类前台输入触发 `3000ms` 独占优先抢占窗口（`human_preemption_lease_ms = 3000`），期间伴侣若请求触发动作将被切换为只读观战。

---

## 二、 伴侣观察总线广播事件契约

所有观察总线事件均采用统一的 JSON 封包结构：

```json
{
  "event_id": "evt_9a8b7c6d5e",
  "topic": "companion.step_observed",
  "timestamp": 1791806400120,
  "session_id": "sess_8f3a9e21",
  "payload": {}
}
```

### 标准广播主题清单 (Event Topics)

| 主题名称 (Topic) | 触发时机 | 核心载荷字段 (`payload`) | 伴侣典型用途 |
| :--- | :--- | :--- | :--- |
| `companion.session_started` | 序章会话或世界初始化完成 | `session_id`, `character_snapshot`, `pack_id` | 播报初始角色背景、出生地域与开局提示 |
| `companion.step_observed` | 推进至新的剧情或交互节点 | `step_index`, `current_node_id`, `hydrated_text`, `available_choices` | 解析当前剧情文本与可用分支利弊 |
| `companion.choice_committed` | 玩家或测试器提交分支决策 | `step_index`, `choice_id`, `choice_label` | 记录决策偏好或给出即时反馈 |
| `companion.mutation_applied` | 结算状态突变事件 | `mutation_type`, `delta_summary` | 提示属性、资产、声望或装备清单变动 |
| `companion.session_completed` | 抵达终态节点或会话结束 | `transcript_summary`, `final_character` | 生成本轮完整经历总结 |
| `agent_hud_packet_streamed` | 主页 HUD 单步遥测切片装配完成 | `envelope`, `observation`, `causal_deltas`, `action_space` | 同步实时状态并判定当前可执行操作空间 |

---

## 三、 本地回环跨进程 IPC 协议 (`kalar.companion.ipc.v1`)

外部 Python / Node.js 伴侣工具与 IDE 插件可通过 TCP 回环接口连接引擎内建伴侣服务，无需读写引擎工程文件：

- **绑定地址**：默认仅监听本地回环 `127.0.0.1:19420`（亦可通过启动参数/环境变量重映射动态端口），严禁暴露到公网网卡。
- **传输格式**：单行 UTF-8 JSON 对象，以 `\n` 分隔（NDJSON）。
- **口令鉴权**：建立连接后须通过 `auth` 指令或首帧携带 `"auth_token"` 完成会话口令校验（口令由宿主通过环境变量或临时启动参数注入，严禁在脚本或文档中硬编码）。

### 支持的官方 IPC 指令方法

| 方法 (`method`) | 参数示例 (`params`) | 职责说明 |
| :--- | :--- | :--- |
| `auth` | `{"auth_token": "..."}` | 执行连接级会话口令校验 |
| `ping` | `{}` | 探测伴侣服务存活状态与绑定端口 |
| `get_observation` | `{}` | 拉取当前无头推演节点与可交互选项快照 |
| `step` | `{"choice_id": "NODE_EXPLORE"}` | 向推演会话提交单步抉择推进 |
| `rollback` | `{}` | 安全回滚至上一稳定历史快照节点 |
| `inspect_blackbox` | `{}` | 读取黑匣子最近诊断快照与事件尾迹 |
| `hot_reload_poll` | `{}` | 通知运行期模组监听器扫描新增/变更配置并热重载 |
| `hot_reload_status` | `{}` | 查询热重载监听器运行态与累计重载次数 |

> 完整无依赖 Python / Node.js 客户端接入参考实现详见 [`../examples/companion_ipc/README.md`](../examples/companion_ipc/README.md)。

---

## 四、 现场黑匣子诊断转储规范 (`Diagnostic Dump`)

当模组出现未知占位符、数据缺失或拓扑异常时，引擎立即捕获错误现场并生成结构化转储报告（`diagnostic_dump_<dump_id>.json`），帮助创作者直接定位自身 MOD 的问题节点与修复方式，同时严格脱敏屏蔽宿主底层实现细节：

### 1. 标准转储载荷模型

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "dump_id": "dump_err_20261012_982341",
  "timestamp": 1791806400560,
  "engine_api_version": "1.0.0",
  "session_id": "sess_8f3a9e21",
  "failure_context": {
    "failing_pack_id": "mod_frontier_awakening",
    "failing_node_id": "NODE_STEP_UNSTABLE",
    "error_code": "ERR_UNKNOWN_PLACEHOLDER",
    "exception_message": "Node text contains unregistered placeholder: {INVALID_MACRO}",
    "diagnostic_frames": [
      "stage:text_hydration",
      "stage:dag_step_transition"
    ]
  },
  "character_snapshot": {
    "player_name": "瓦兰之剑",
    "race": "HUMAN",
    "origin_id": "IMPERIAL_NOBLE",
    "attributes": {"STR": 4, "CON": 3, "INT": 5, "AGI": 3, "SPR": 3, "VIT": 3},
    "gold": 500
  },
  "recent_event_tail": [
    {
      "step_index": 1,
      "event": "companion.choice_committed",
      "choice_id": "NODE_STEP_EXPLORE"
    },
    {
      "step_index": 2,
      "event": "companion.step_observed",
      "node_id": "NODE_STEP_EXPLORE"
    },
    {
      "step_index": 2,
      "event": "companion.choice_committed",
      "choice_id": "NODE_STEP_UNSTABLE"
    }
  ],
  "suggested_fix": "请检查 mod_frontier_awakening 中 NODE_STEP_UNSTABLE 的文案模板，将 {INVALID_MACRO} 替换为 capabilities.json 声明的合法占位符。"
}
```

### 2. 字段定位指引
- `failure_context`：准确指出触发故障的模组 ID、DAG 节点 ID、标准错误码及阶段性诊断标签（不泄漏内部源码文件名与行号）。
- `recent_event_tail`：从有界环形缓冲提取的故障前最近数步事件足迹，便于复现问题决策链。
- `suggested_fix`：针对该错误码自动生成的面向 MOD 字段的修复建议。

---

## 五、 异常阻断与安全自愈生命周期

```mermaid
sequenceDiagram
    autonumber
    participant Flow as "推演会话 / 模组内容执行"
    participant Guard as "黑匣子异常守卫"
    participant Dump as "诊断快照落盘器"
    participant Recovery as "安全回退控制器"

    Flow->>Guard: 检测到模组字段或运行态异常
    Guard->>Guard: 拦截异常穿透，阻断进程闪退
    Guard->>Dump: 收集角色面板与环形缓冲事件尾迹
    Dump->>Dump: 输出诊断文件至 user://logs/blackbox/
    Guard->>Recovery: 触发安全降级回退
    Recovery->>Flow: 回滚至上一个已验证稳定节点
    Flow-->>Flow: 平稳维持可运行状态并提示 MOD 错误横幅
```

1. **瞬态阻断**：隔离错误分支，避免单份异常 MOD 数据波及宿主稳定性。
2. **本地可追溯落盘**：结构化诊断文件输出至受控用户日志目录（`user://logs/blackbox/`）或标准输出供修复工具消费。
3. **自动安全回退**：回退至最近安全节点并展示友好提示，保障游戏流程不中断。
