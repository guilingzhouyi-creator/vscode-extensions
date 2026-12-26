# 后端对外协议与接口契约目录 (`backend/contracts/`)

> 定位：独立于 `backend/domains/` 与 `backend/infrastructure/` 的纯声明式跨端协议契约层（零可变业务状态、零 UI 表现依赖）。

## 会话链路

[会话链路接口候选](session-lifecycle.md)提供 11 环动作、字段、权限、数据流向图、架构图及冻结条件。

## 目录结构

| 子目录 | 职责 | 核心类型 |
| :--- | :--- | :--- |
| `envelopes/` | 统一请求/响应信封与对象池工厂 | `ClientRequestEnvelopeDTO`, `UnifiedResponseEnvelopeDTO`, `UnifiedProtocolFactory` |
| `protocols/` | 各领域协议域标识、动作常量与标准载荷键 | `AccountProtocol`, `WorldGatewayProtocol`, `CharacterPrologueProtocol`, `HudResidentProtocol`, `EscMenuProtocol`, `LifecycleProtocol`, `GameplaySocialProtocol` |
| `events/` | 跨端 EventBus 事件通道白名单契约 | `HudEventContract`, `LifecycleEventContract` |
| `endpoints/` | 端点四向接线元数据描述符与全局目录 | `ProtocolEndpointDescriptor`, `BackendProtocolCatalog` |

## 新增后端对外接口 4 步检查单

1. **声明协议常量**：在对应 `protocols/*_protocol.gd` 声明 `ACTION_*` 与 `KEY_*`，在后端 `*ProtocolHandler` 中引用常量并实现逻辑。
2. **登记目录与配置**：在 `endpoints/backend_protocol_catalog.gd` 与 `config/infrastructure/contracts.json` (`endpoints`) 登记 `(domain, action_type)`、`auth_policy`、`actor_policy`、`boundary_service`、`boundary_method` 与 `ui_wiring_policy`（`REQUIRED` / `DEFERRED` + `deferred_phase` / `AGENT_OR_TEST_ONLY`）。
3. **补齐边界接口与适配**：在 `frontend/domain_boundary/interfaces/i_*.gd`、`services/real_*.gd`、`mocks/mock_*.gd` 对等声明边界方法并通过 `RealProtocolBridge` 转发。
4. **运行四向防漏接门禁**：执行 `python3.12 -X utf8 scripts/py/audit_protocol_wiring.py --strict`（并同步跑通 `check-gdscript.ps1` 与 `audit-all.ps1`）。
