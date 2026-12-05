# 会话链路接口候选

适用范围为本机单宿主与单个活跃会话。联机配置可以提供能力和档案展示信息，远端权威接入另行验收。本文记录 Phase 138 候选接口，稳定发布版本与旧调用退役日期待冻结验收确认。

## 调用与返回

[端点目录](endpoints/backend_protocol_catalog.gd)定义域、动作、认证及客户端适配要求。[请求信封](envelopes/client_request_envelope_dto.gd)包含字符串 `domain`、`action_type`、`request_id`、`session_token`、`account_id`、`character_id`、`actor_type`，字典 `payload` 及整数 `lease_nonce`、`client_timestamp_ms`。`request_id` 关联诊断。客户端时间戳单位为毫秒。缺省标识为空字符串，`actor_type` 缺省为 `HUMAN_UI`，缺省字典为空，缺省整数为 0。反序列化按已声明的字段读取。凭据仅用于认证调用，不应进入诊断、事件或样例。

[响应信封](envelopes/unified_response_envelope_dto.gd)含 `request_id`、`success`、`error_code`、`error_message`、`message_key`、`message_parameters`、`data`、`causal_delta`、`server_timestamp_ms`。客户端按 `success`、`error_code` 和 `data` 决定下一步，展示优先使用 `message_key` 及参数。

| 环节 | 域与动作 | 前置状态与结果 |
| --- | --- | --- |
| 注册 | `account` · `REGISTER_ACCOUNT`、`LOGIN_LOCAL` | 本机匿名可用。注册负载含 `username`、`password_plain`，可选 `auto_login`。会话建立成功后才使用返回的令牌。 |
| 网关选档 | `world_gateway` · `ENTER_GATEWAY`、`PROBE_MODES`、`LIST_WORLDS`、`SELECT_MODE`、`SELECT_OR_CREATE_WORLD`、`ENTER_WORLD` | 需要有效会话。`phase` 与 `context` 表示当前网关阶段和档案绑定。选档后仍须观察入世结果。 |
| 创角 | `character_creation` · `GET_CREATION_UI_SNAPSHOT`、`ROLL_CHARACTER_PREVIEW`、`CREATE_AUTHORITATIVE_CHARACTER` | 绑定可创角的档位。使用创角快照给出的选项，提交由服务验证并保存角色初档。 |
| 序章 | `prologue` · `START_PROLOGUE`、`GET_PROLOGUE_STATE`、`ADVANCE_PROLOGUE`、`COMPLETE_PROLOGUE`、`SKIP_PROLOGUE` | 绑定当前角色。读取状态后提交分支，阶段结果以持久化检查点为准。完成后观察世界交接。 |
| 常驻 HUD | `world_state` · `PULL_HUD_SNAPSHOT` | 使用活跃世界的 `world_active` 和 `hud_snapshot`。快照包括 `world_generation`、`world_revision`、角色、数值、钱包及嵌套日历和任务。 |
| ESC | `world_state` · `ESC_GET_MENU_STATE`、`ESC_QUERY_READINESS`、`ESC_SAVE_GAME`、`ESC_EXIT_TO_GATEWAY`、`ESC_QUIT_GAME` | 就绪度供展示，执行时按权威状态复核。退回档案和结束进程使用不同动作。 |
| 退出世界 | `world_gateway` · `EXIT_WORLD_TO_GATEWAY` | 活跃世界保存并退场，保留账号会话。保存失败时保留世界以便再次尝试。 |
| 切换网关 | `world_gateway` · `SWITCH_GATEWAY_MODE` | 退出活跃世界后选择目标模式。未配置远端权威时检查能力结果，并可返回单机。 |
| 退出账号 | `account` · `LOGOUT_ACCOUNT`，兼容 `lifecycle` · `LOGOUT_TO_MENU` | 撤销当前会话后回到账号入口。退出失败时使用响应中的阶段和错误。 |
| 账号首页 | `account` · `GET_ACCOUNT_HOME_VIEW_MODEL` | 支持匿名态。登出后以无令牌请求读取首页。 |
| 退出进程 | `lifecycle` · `REQUEST_GRACEFUL_SHUTDOWN`，本机宿主入口 | 公共停机请求使用有效人类会话。账号首页匿名退出用宿主入口。宿主只读取允许退出的终态。公共 `FORCE_SHUTDOWN` 返回拒绝。 |

匿名白名单和 Agent 限制由端点目录及调度守卫执行。宿主能力从本机入口获取。客户端提供的角色、槽位及战斗状态需要与当前绑定核对。账号槽位列表和解绑拒绝负载中与鉴权账户不同的账号标识。旧的 `TICK_WORLD_CLOCK` 动作目前返回只读快照。宿主帧发布待发送的 HUD，模拟事件推进历法。前端后续接线使用快照拉取和事件。

以下是账号首页匿名请求。示例省略可缺省字段。

```json
{"request_id":"account-home-1","domain":"account","action_type":"GET_ACCOUNT_HOME_VIEW_MODEL","actor_type":"HUMAN_UI","payload":{}}
```

本机窗口关闭通过 `GameLifecycleService.request_host_window_close()` 进入生命周期服务。[停机 DTO](../domains/lifecycle/dto/game_shutdown_dto.gd)中，宿主读取 `can_exit_process`、`current_phase`、`is_save_completed`、`failed_stage`、`stage_results` 与资源结果。仅 `success` 为真且阶段为 `STOPPED` 时允许退出。失败响应应保留诊断字段供后续处理。

| 错误码 | 调用方处理 |
| --- | --- |
| `ERR_UNAUTHORIZED` | 清除失效会话并重新登录，或恢复到当前受权的账号和角色。 |
| `ERR_AGENT_PRIVILEGE_BLOCKED` | 结束该 Agent 操作。 |
| `ERR_PREEMPTED_BY_HUMAN` | 交还人类控制。 |
| `ERR_NO_PROLOGUE_CONTEXT` | 重新查询已选档位和序章状态。 |
| `ERR_SAVE_FAILED` | 保留当前界面和会话，呈现恢复或重试选项。 |
| `ERR_SAVE_GUARD_BLOCKED` | 查询最新就绪度后重试。 |
| `ERR_SLOT_WORLD_MISMATCH`、`FILE_NOT_EXIST` | 保留档案选择，提示核对档案归属或读取失败。 |

## 序章推进回执

`ADVANCE_PROLOGUE` 可在 `payload` 中携带不超过 128 字符的非空 `operation_id`。使用操作标识时同时提交 `expected_revision` 和分支 `choice_id`（省略分支时使用 `NEXT`）。回执与剧情检查点、角色结算一起写到当前账号的世界档位。未完成序章的同一账号、世界、档位及角色可以在重载后用原操作标识和输入取回之前的结果。复用操作标识并更改输入返回 `ERR_PROLOGUE_OPERATION_CONFLICT`。每个成功推进的进度版本保存一条回执。省略操作标识的既有调用继续按进度版本校验。

## HUD 事件顺序

用[事件契约](events/hud_event_contract.gd)读取实际配置通道。监听 `world_state.snapshot_published` 后拉取一次 `PULL_HUD_SNAPSHOT` 作为基线，用 `world_generation` 判断归属、用 `world_revision` 拒绝倒序快照。退出世界时释放订阅，重入后重新拉取。`world_state.stat_mutated` 和 `world_state.wallet_mutated` 可提示刷新，完整显示以权威快照为准。

## 数据流向图

```mermaid
flowchart TD
  R["注册 / 登录 → 账号会话"] --> G["选档 → 冻结当前档位绑定"]
  G --> C["空档 → 创角初档"]
  C --> P["序章推进 → 检查点与角色结算"]
  G -->|已有角色| V["读取与校验世界档"]
  P -->|完结或跳过| V
  V -->|成功激活| H["HUD 首帧与持续快照"]
  V -->|恢复失败| G
  H --> E["ESC → 查询保存和退出就绪度"]
  E -->|退出到世界档案| S["保存 → 退场 → 保留账号会话"]
  S -->|保存失败| H
  S --> M["切换网关模式 → 能力结果"]
  M --> L["登出 → 撤销会话"]
  L --> A["读取匿名账号首页"]
  A --> Q["本机宿主请求停机"]
  E -->|直接退出游戏| Q
  Q --> T["停机结果 → 宿主读取退出许可"]
```

## 整体架构图

```mermaid
flowchart LR
  C["协议调用者"] --> D["端点目录 / 调度器"]
  I["本机宿主入口"] --> L["生命周期服务"]
  D --> A["账号与会话"]
  D --> G["网关状态机"]
  D --> P["创角与序章"]
  D --> E["HUD 与 ESC"]
  D --> L
  A --> AR["账号仓储与档位索引"]
  P --> AR
  G --> S["世界档位与持久化"]
  G --> W["世界运行态与时钟"]
  W --> B["领域事件总线"]
  B --> E
  E --> L
  L --> W
  L --> S
  L --> O["宿主停机结果"]
```

## 冻结前待完成

- 统一公开端点的版本、允许阶段、数据与错误字典，并提供每条变更动作的序列化样例和兼容周期。
- 将 `ADVANCE_PROLOGUE` 的持久回执语义推广到创角、序章交接及其他持久命令，补齐会话世代与迟到事件验证。
- 主网关、二次装载和可选初档预占均使用作用域键。仍需逐项验证清槽、封面、历史数据迁移、备份恢复和提交失败时的回滚。
- 发布可分发的密码派生依赖并验证旧凭据迁移。补齐 HUD 生产者、来源认证和停机故障矩阵。
- 冻结后接线范围包括账号主页、网关档案、创角与序章、HUD 快照、ESC 守卫与双分支，以及 `AppRoot` 对宿主停机结果的消费。既有 `next_view` 等兼容字段待切换完成后确定退役期。
