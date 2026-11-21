# ==============================================================================
# 模块归属: 业务领域层 (Domains · 生命周期集群 (Lifecycle Domain))
# 文件路径: res://backend/domains/lifecycle/services/lifecycle_protocol_handler.gd
# 架构定位: Domain Protocol Action Handler
# 依赖与触发: 上游: UnifiedProtocolDispatcher | 下游: GameLifecycleService, EscMenuBackendService
# 配置与信号: 契约 config/infrastructure/contracts.json
# 职责说明: 承接并解算生命周期领域客户端协议动作，分发优雅停机与安全退出。
# 退出语义与设计依据: 卡拉尔领域第一性原理 (Inv-SYMMETRIC-TEARDOWN-4)
# ==============================================================================

## LifecycleProtocolHandler：生命周期领域客户端协议动作分发处理器
class_name LifecycleProtocolHandler
extends RefCounted

## 分发并处理生命周期领域客户端协议动作（暂停/恢复/登出/停机）
static func dispatch(request: ClientRequestEnvelopeDTO, gateway: Variant) -> UnifiedResponseEnvelopeDTO:
	# 1. 优先转发 ESC 菜单子协议
	if request.action_type.begins_with("ESC_"):
		return EscMenuBackendService.handle_esc_action(request, gateway)
	var request_payload: Dictionary = request.payload if request.payload is Dictionary else {}
	# 2. 按协议动作分发暂停、登出、强停与优雅停机
	match request.action_type:
		LifecycleProtocol.ACTION_PAUSE_GAME, LifecycleProtocol.ACTION_RESUME_GAME:
			var is_paused := (request.action_type == LifecycleProtocol.ACTION_PAUSE_GAME)
			var pause_result := GameLifecycleService.set_paused_state(is_paused, "LIFECYCLE")
			var is_pause_succeeded := bool(pause_result.get("success", false))
			if is_pause_succeeded:
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, pause_result, "protocol.lifecycle.pause_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id, String(pause_result.get("error_code", BackendErrorCodes.ERR_PAUSE_TRANSITION)),
				{}, pause_result
			)

		LifecycleProtocol.ACTION_LOGOUT_TO_MENU:
			var logout_request := GameLifecycleService.build_shutdown_request(request, GameLifecycleModel.ExitReason.USER_LOGOUT_TO_MENU)
			return _execute_soft_logout_response(request.request_id, gateway, logout_request)

		LifecycleProtocol.ACTION_FORCE_SHUTDOWN:
			var force_request := GameLifecycleService.build_shutdown_request(request, int(request_payload.get("exit_reason", GameLifecycleModel.ExitReason.USER_DESKTOP_QUIT)))
			var force_response := GameLifecycleService.execute_force_shutdown(force_request)
			var is_force_succeeded := bool(force_response != null and force_response.success)
			if is_force_succeeded:
				HumanControlLeaseManager.release_lease()
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, force_response.to_dto() if force_response != null else {}, "protocol.lifecycle.quit_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(force_response.error_code) if force_response != null else BackendErrorCodes.ERR_FORCE_SHUTDOWN,
				{}, force_response.to_dto() if force_response != null else {}
			)

		LifecycleProtocol.ACTION_REQUEST_GRACEFUL_SHUTDOWN:
			var shutdown_request := GameLifecycleService.build_shutdown_request(request, int(request_payload.get("exit_reason", GameLifecycleModel.ExitReason.USER_DESKTOP_QUIT)))
			if shutdown_request.exit_reason == GameLifecycleModel.ExitReason.USER_LOGOUT_TO_MENU and not bool(request_payload.get("full_teardown", false)):
				return _execute_soft_logout_response(request.request_id, gateway, shutdown_request)
			var shutdown_response := GameLifecycleService.execute_graceful_shutdown(shutdown_request)
			var is_shutdown_succeeded := bool(shutdown_response != null and shutdown_response.success)
			if is_shutdown_succeeded:
				HumanControlLeaseManager.release_lease()
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, shutdown_response.to_dto() if shutdown_response != null else {}, "protocol.lifecycle.quit_ok"
				)
			var error_code := String(shutdown_response.error_code) if shutdown_response != null else BackendErrorCodes.ERR_SHUTDOWN_FAILED
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id, error_code, {}, shutdown_response.to_dto() if shutdown_response != null else {}
			)
	# 3. 未识别动作返回标准未处理响应
	return UnifiedProtocolFactory.create_unhandled_action_response(request.request_id, request.action_type)

## 执行退回主菜单的软登出流程并释放会话与租约
static func _execute_soft_logout_response(
	request_id: String,
	gateway: Variant,
	shutdown_request: GameShutdownDTO.Request
) -> UnifiedResponseEnvelopeDTO:
	var logout_response := GameLifecycleService.execute_logout_to_menu(shutdown_request)
	var is_logout_succeeded := bool(logout_response != null and logout_response.success)
	var payload_map := logout_response.to_dto() if logout_response != null else {}
	if is_logout_succeeded:
		if gateway != null and gateway.has_method("logout"):
			gateway.call("logout")
		WorldSessionRuntimeService.revoke_account_session()
		HumanControlLeaseManager.release_lease()
		return UnifiedProtocolFactory.create_ok_with_key(
			request_id, payload_map, "protocol.lifecycle.logout_menu_ok"
		)
	var menu_error_code := String(logout_response.error_code) if logout_response != null else BackendErrorCodes.ERR_LOGOUT_TO_MENU_FAILED
	return UnifiedProtocolFactory.create_error_from_code(
		request_id, menu_error_code, {}, payload_map
	)
