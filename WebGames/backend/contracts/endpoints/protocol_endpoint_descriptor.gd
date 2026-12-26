# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 端点接线描述符模型)
# 文件路径: res://backend/contracts/endpoints/protocol_endpoint_descriptor.gd
# 架构定位: Value Object DTO / Wiring Metadata Model
# 依赖与触发: 上游: BackendProtocolCatalog | 下游: 契约守卫测试, audit_protocol_wiring.py | 运行时: Godot 4.x
# 职责说明: 定义单个后端协议端点的鉴权、操作者策略、前端领域边界映射及 UI 消费策略强类型元数据
# 退出语义与设计依据: 纯只读契约模型；设计依据: 四向防遗漏接线门禁元数据契约 (Endpoint Wiring Contract)
# ==============================================================================

## ProtocolEndpointDescriptor：描述单个后端协议动作的完整四向接线元数据
class_name ProtocolEndpointDescriptor
extends RefCounted

## 需持有有效登录会话令牌策略
const AUTH_REQUIRED: String = "REQUIRED"
## 允许未登录匿名会话直通策略
const AUTH_ANONYMOUS_ALLOWED: String = "ANONYMOUS_ALLOWED"

## 仅允许人类 UI 调用策略
const ACTOR_HUMAN_ONLY: String = "HUMAN_ONLY"
## 同时允许人类 UI 与智能体调用策略
const ACTOR_HUMAN_AND_AGENT: String = "HUMAN_AND_AGENT"

## 必须已被前端视图/系统接线消费
const UI_WIRING_REQUIRED: String = "REQUIRED"
## 显式登记暂缓前端接线并锚定后续开发阶段
const UI_WIRING_DEFERRED: String = "DEFERRED"
## 仅供智能体或测试通道消费，无需人类 UI 接线
const UI_WIRING_AGENT_OR_TEST_ONLY: String = "AGENT_OR_TEST_ONLY"

## 目标协议域名称
var domain: String = ""
## 目标协议动作常量值
var action_type: String = ""
## 所属交互链路编码
var link_id: String = ""
## 会话鉴权策略
var auth_policy: String = AUTH_REQUIRED
## 操作者权限策略
var actor_policy: String = ACTOR_HUMAN_ONLY
## 前端 ServiceContainer 服务访问器名称
var boundary_service: String = ""
## 前端领域边界接口方法名称
var boundary_method: String = ""
## UI 消费强制策略
var ui_wiring_policy: String = UI_WIRING_DEFERRED
## 当 ui_wiring_policy 为 DEFERRED 时的目标接线阶段编码
var deferred_phase: String = ""

## 构建并初始化只读协议端点描述符实例
static func create_descriptor(
	target_domain: String,
	target_action: String,
	target_link: String,
	target_auth: String,
	target_actor: String,
	target_service: String,
	target_method: String,
	target_ui_policy: String,
	target_deferred_phase: String = ""
) -> ProtocolEndpointDescriptor:
	var descriptor := ProtocolEndpointDescriptor.new()
	descriptor.domain = target_domain
	descriptor.action_type = target_action
	descriptor.link_id = target_link
	descriptor.auth_policy = target_auth
	descriptor.actor_policy = target_actor
	descriptor.boundary_service = target_service
	descriptor.boundary_method = target_method
	descriptor.ui_wiring_policy = target_ui_policy
	descriptor.deferred_phase = target_deferred_phase
	return descriptor

## 生成端点的全局唯一复合键值 (<domain>:<action_type>)
func endpoint_key() -> String:
	return "%s:%s" % [domain, action_type]

## 校验当前端点描述符结构完整性与 DEFERRED 显式阶段标记约束
func validate_integrity() -> Dictionary:
	var error_reasons: Array[String] = []
	if domain.is_empty():
		error_reasons.append("ERR_EMPTY_DOMAIN")
	if action_type.is_empty():
		error_reasons.append("ERR_EMPTY_ACTION_TYPE")
	if auth_policy not in [AUTH_REQUIRED, AUTH_ANONYMOUS_ALLOWED]:
		error_reasons.append("ERR_INVALID_AUTH_POLICY")
	if actor_policy not in [ACTOR_HUMAN_ONLY, ACTOR_HUMAN_AND_AGENT]:
		error_reasons.append("ERR_INVALID_ACTOR_POLICY")
	if ui_wiring_policy not in [UI_WIRING_REQUIRED, UI_WIRING_DEFERRED, UI_WIRING_AGENT_OR_TEST_ONLY]:
		error_reasons.append("ERR_INVALID_UI_POLICY")
	if ui_wiring_policy == UI_WIRING_DEFERRED and deferred_phase.is_empty():
		error_reasons.append("ERR_DEFERRED_WITHOUT_PHASE")
	if actor_policy == ACTOR_HUMAN_ONLY and ui_wiring_policy == UI_WIRING_REQUIRED:
		if boundary_service.is_empty() or boundary_method.is_empty():
			error_reasons.append("ERR_REQUIRED_MISSING_BOUNDARY")
	return {"valid": error_reasons.is_empty(), "errors": error_reasons}

## 序列化当前端点描述符为标准字典结构
func to_dto() -> Dictionary:
	return {
		"domain": domain,
		"action_type": action_type,
		"link_id": link_id,
		"auth_policy": auth_policy,
		"actor_policy": actor_policy,
		"boundary_service": boundary_service,
		"boundary_method": boundary_method,
		"ui_wiring_policy": ui_wiring_policy,
		"deferred_phase": deferred_phase
	}
