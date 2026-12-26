# ==============================================================================
# 模块归属: 前端领域边界层 (Frontend · Domain Boundary Services)
# 文件路径: res://frontend/domain_boundary/services/real_protocol_bridge.gd
# 架构定位: Domain Boundary Shared Protocol Helper
# 依赖与触发: 上游: Real*Service 适配器 | 下游: UnifiedProtocolFactory, UnifiedProtocolDispatcher,
# WorldSessionRuntimeService
# 职责说明: 单源收敛人类 UI 统一协议请求信封构造、活跃凭据注入与异步回调分发，消除各服务适配器重复路由样板。
# 退出语义与设计依据: 卡拉尔领域边界单一路由原则与零逻辑重复规范
# ==============================================================================

## RealProtocolBridge：前端领域边界共享统一协议分发桥接器
class_name RealProtocolBridge
extends RefCounted

## 构造人类 UI 请求信封并分发至后端统一协议调度器（借用并立即归还请求信封以消除同步热路径堆分配）
static func dispatch_human(
	domain: String,
	action_type: String,
	request_payload: Dictionary,
	account_id: String,
	token: String,
	character_id: String = ""
) -> UnifiedResponseEnvelopeDTO:
	var effective_account_id := account_id if not account_id.is_empty() else WorldSessionRuntimeService.get_active_account_id()
	var effective_token := token if not token.is_empty() else WorldSessionRuntimeService.get_active_session_token()
	var effective_character_id := character_id if not character_id.is_empty() else WorldSessionRuntimeService.get_active_character_id()
	var request_envelope := UnifiedProtocolFactory.borrow_human_request(
		domain, action_type, request_payload, effective_token, effective_account_id, effective_character_id, false
	)
	var response_envelope := UnifiedProtocolDispatcher.dispatch_request(request_envelope)
	UnifiedProtocolFactory.recycle_request_envelope(request_envelope)
	return response_envelope

## 基于显式凭证分发协议请求并按规范结构触发异步回调
static func dispatch_and_reply(
	domain: String,
	action_type: String,
	request_payload: Dictionary,
	account_id: String,
	token: String,
	result_callback: Callable,
	result_key: String = "data",
	fallback_value: Variant = {},
	character_id: String = ""
) -> void:
	var safe_payload: Dictionary = request_payload if request_payload != null else {}
	var service_response := dispatch_human(domain, action_type, safe_payload, account_id, token, character_id)
	reply_callback(result_callback, service_response, result_key, fallback_value)
	UnifiedProtocolFactory.recycle_response_envelope(service_response)

## 自动读取当前活跃会话凭证（Account/Token/Character）分发动作用信封
static func dispatch_active_session(
	domain: String,
	action_type: String,
	extra_payload: Dictionary,
	result_callback: Callable,
	result_key: String = "data",
	fallback_value: Variant = {}
) -> void:
	var account_id := WorldSessionRuntimeService.get_active_account_id()
	var session_payload := {"account_id": account_id}
	if extra_payload != null and not extra_payload.is_empty():
		session_payload.merge(extra_payload, true)
	var service_response := dispatch_human(domain, action_type, session_payload, account_id, WorldSessionRuntimeService.get_active_session_token())
	reply_callback(result_callback, service_response, result_key, fallback_value)
	UnifiedProtocolFactory.recycle_response_envelope(service_response)

## 将后端 UnifiedResponseEnvelopeDTO 统一解包为前端领域边界回调字典
static func reply_callback(
	result_callback: Callable,
	service_response: UnifiedResponseEnvelopeDTO,
	result_key: String = "data",
	fallback_value: Variant = {}
) -> void:
	if not result_callback.is_valid():
		return
	if service_response == null:
		result_callback.call({
			"success": false,
			"error_code": "ERR_PROTOCOL_NULL_RESPONSE",
			"message": "ERR_PROTOCOL_NULL_RESPONSE",
			result_key: fallback_value
		})
		return
	var output_value: Variant = service_response.data if service_response.data != null else fallback_value
	if result_key != "data":
		output_value = service_response.data.get(result_key, fallback_value) if service_response.data is Dictionary else fallback_value
	var error_code := str(service_response.error_code).strip_edges()
	if not service_response.success and error_code.is_empty():
		error_code = "ERR_PROTOCOL_DISPATCH_FAILED"
	var message_text := str(service_response.error_message)
	if not service_response.success and message_text.is_empty():
		message_text = error_code
	result_callback.call({
		"success": service_response.success,
		"error_code": error_code,
		"message": message_text,
		result_key: output_value
	})

## 同步分发协议并返回扁平化结果字典（保留响应 data 的顶层字段及 success/error_code）
static func dispatch_flat(domain: String, action_type: String, request_payload: Dictionary = {}) -> Dictionary:
	var service_response := dispatch_human(domain, action_type, request_payload, "", "", "")
	if service_response == null:
		return {"success": false, "error_code": "ERR_PROTOCOL_NULL_RESPONSE"}
	var flattened: Dictionary = (service_response.data as Dictionary).duplicate(true) if (service_response.data is Dictionary and not (service_response.data as Dictionary).is_empty()) else {}
	flattened["success"] = service_response.success
	flattened["error_code"] = str(service_response.error_code)
	flattened["message"] = str(service_response.error_message)
	UnifiedProtocolFactory.recycle_response_envelope(service_response)
	return flattened
