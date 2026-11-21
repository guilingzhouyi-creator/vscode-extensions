# ==============================================================================
# 模块归属: 业务领域层 (Domains · 世界网关集群 (World Gateway Domain))
# 文件路径: res://backend/domains/world_gateway/world_gateway_protocol_handler.gd
# 架构定位: Domain Protocol Action Handler
# 依赖与触发: 上游: UnifiedProtocolDispatcher | 下游: WorldGatewayFSM, ModeReadinessProbe
# 配置与信号: 契约 config/infrastructure/contracts.json
# 职责说明: 承接并解算世界网关领域客户端协议动作，分发网关进入、模式探测、档案选择与模式切换。
# 退出语义与设计依据: 卡拉尔领域第一性原理 (Inv-GATEWAY-AUTH-2)
# ==============================================================================

## WorldGatewayProtocolHandler：世界网关领域客户端协议动作分发处理器
class_name WorldGatewayProtocolHandler
extends RefCounted

## 分发客户端世界网关协议请求至状态机并返回统一响应包
static func dispatch(request: ClientRequestEnvelopeDTO, gateway: WorldGatewayFSM) -> UnifiedResponseEnvelopeDTO:
	if request.action_type.begins_with("ESC_"):
		return EscMenuBackendService.handle_esc_action(request, gateway)

	var active_gateway := gateway
	if active_gateway == null and not request.account_id.is_empty():
		active_gateway = WorldGatewayFSM.new(request.account_id)
		WorldSessionRuntimeService.bind_gateway(active_gateway)
	if active_gateway == null:
		return UnifiedProtocolFactory.create_error_from_code(
			request.request_id, BackendErrorCodes.ERR_GATEWAY_NOT_BOUND
		)

	var request_payload: Dictionary = request.payload if request.payload is Dictionary else {}
	var world_response := _dispatch_world_and_session_action(request, request_payload, active_gateway)
	if world_response != null:
		return world_response
	var mod_response := _dispatch_mod_and_realm_action(request, request_payload, active_gateway)
	if mod_response != null:
		return mod_response
	return UnifiedProtocolFactory.create_unhandled_action_response(request.request_id, request.action_type)


## 分发世界档案查询、选档、入界、离界与模式切换动作
static func _dispatch_world_and_session_action(
	request: ClientRequestEnvelopeDTO,
	request_payload: Dictionary,
	active_gateway: WorldGatewayFSM
) -> UnifiedResponseEnvelopeDTO:
	# 按请求动作类型分派网关入站、探测、选档、入界、离界与模式切换
	match request.action_type:
		"ENTER_GATEWAY":
			return WorldGatewaySessionActionHelper.handle_enter_gateway(request, active_gateway)
		"PROBE_MODES":
			var reports := ModeReadinessProbe.probe_all_modes(active_gateway.context.account_id)
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, {"probe_reports": reports}, "protocol.gateway.probe_ok"
			)
		"LIST_WORLDS":
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, {"worlds": active_gateway.list_world_archives()}, "protocol.gateway.list_worlds_ok"
			)
		"SELECT_MODE", "SELECT_OR_CREATE_WORLD":
			return WorldGatewaySessionActionHelper.handle_select_or_create_world(request, request_payload, active_gateway)
		"ATTACH_READY_CHARACTER":
			var target_character_id := str(request_payload.get("character_id", request.character_id))
			if target_character_id.is_empty():
				target_character_id = active_gateway.context.active_character_id
			var attach_result := active_gateway.attach_ready_character(target_character_id)
			var is_attach_succeeded := bool(attach_result.get("success", false))
			if is_attach_succeeded:
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, attach_result, "protocol.gateway.attach_char_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(attach_result.get("error_code", BackendErrorCodes.ERR_ATTACH_CHARACTER)),
				{}, attach_result, String(attach_result.get("message", ""))
			)
		"ENTER_WORLD":
			return WorldGatewaySessionActionHelper.handle_enter_world(request, request_payload, active_gateway)
		"DELETE_WORLD":
			return WorldGatewaySessionActionHelper.handle_delete_world(request, request_payload, active_gateway)
		"EXIT_WORLD_TO_GATEWAY":
			return WorldGatewaySessionActionHelper.handle_exit_world_to_gateway(request, request_payload, active_gateway)
		"SWITCH_GATEWAY_MODE":
			return WorldGatewaySessionActionHelper.handle_switch_gateway_mode(request, request_payload, active_gateway)
	return null


## 分发 MOD 发现预检、勾选切换、锁诊断与联机界域清单校验动作
static func _dispatch_mod_and_realm_action(
	request: ClientRequestEnvelopeDTO,
	request_payload: Dictionary,
	active_gateway: WorldGatewayFSM
) -> UnifiedResponseEnvelopeDTO:
	# 分派 MOD 发现、预检、勾选、诊断与联机界域清单校验
	match request.action_type:
		"DISCOVER_MODS":
			var roots: Array = request_payload.get("custom_roots", []) if request_payload.get("custom_roots") is Array else []
			var enabled_ids: Array = request_payload.get("enabled_pack_ids", ["*"]) if request_payload.get("enabled_pack_ids") is Array else ["*"]
			var discover_result := active_gateway.discover_and_configure_single_player_mods(roots, enabled_ids)
			var is_discover_succeeded := bool(discover_result.get("success", false))
			if is_discover_succeeded:
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, discover_result, "protocol.gateway.discover_mods_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(discover_result.get("error_code", BackendErrorCodes.ERR_DISCOVER_MODS)),
				{}, discover_result, String(discover_result.get("message", ""))
			)
		"PRECHECK_MODS":
			var enabled_pack_ids_override: Array = request_payload.get("enabled_pack_ids", ["*"]) if request_payload.get("enabled_pack_ids") is Array else ["*"]
			var precheck_result: Dictionary = {}
			if request_payload.has("candidate_packs") and request_payload.get("candidate_packs") is Array:
				precheck_result = active_gateway.precheck_and_configure_single_player_mods(request_payload.get("candidate_packs") as Array, enabled_pack_ids_override)
			else:
				var precheck_roots: Array = request_payload.get("custom_roots", []) if request_payload.get("custom_roots") is Array else []
				precheck_result = active_gateway.discover_and_configure_single_player_mods(precheck_roots, enabled_pack_ids_override)
			var is_precheck_succeeded := bool(precheck_result.get("success", false))
			if is_precheck_succeeded:
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, precheck_result, "protocol.gateway.precheck_mods_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(precheck_result.get("error_code", BackendErrorCodes.ERR_PRECHECK_MODS)),
				{}, precheck_result, String(precheck_result.get("message", ""))
			)
		"LIST_INSTALLED_MODS":
			var list_roots: Array = request_payload.get("custom_roots", []) if request_payload.get("custom_roots") is Array else []
			var list_result := active_gateway.list_installed_mods(list_roots)
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, list_result, "protocol.gateway.list_installed_mods_ok"
			)
		"SET_MOD_SELECTION":
			var selection_ids: Array = request_payload.get("selected_pack_ids", []) if request_payload.get("selected_pack_ids") is Array else []
			var selection_roots: Array = request_payload.get("custom_roots", []) if request_payload.get("custom_roots") is Array else []
			var selection_update_result := active_gateway.set_mod_selection(selection_ids, selection_roots)
			var is_selection_succeeded := bool(selection_update_result.get("success", false))
			if is_selection_succeeded:
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, selection_update_result, "protocol.gateway.set_mods_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(selection_update_result.get("error_code", BackendErrorCodes.ERR_SET_MOD_SELECTION)),
				{}, selection_update_result, String(selection_update_result.get("message", ""))
			)
		"GET_WORLD_MOD_DIAGNOSTICS":
			var diag_world_id := str(request_payload.get("world_id", active_gateway.context.selected_world_id))
			var diag_roots: Array = request_payload.get("custom_roots", []) if request_payload.get("custom_roots") is Array else []
			var diag_result := active_gateway.get_world_mod_diagnostics(diag_world_id, diag_roots)
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, diag_result, "protocol.gateway.mod_diagnostics_ok"
			)
		"VERIFY_REALM_MANIFEST":
			var realm_manifest: Array = request_payload.get("realm_mod_manifest", []) if request_payload.get("realm_mod_manifest") is Array else []
			var realm_roots: Array = request_payload.get("custom_roots", []) if request_payload.get("custom_roots") is Array else []
			var verify_realm_result := active_gateway.verify_and_reconcile_realm_manifest(realm_manifest, realm_roots)
			var is_realm_verified := bool(verify_realm_result.get("success", false))
			if is_realm_verified:
				return UnifiedProtocolFactory.create_ok_with_key(
					request.request_id, verify_realm_result, "protocol.gateway.verify_realm_ok"
				)
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(verify_realm_result.get("error_code", BackendErrorCodes.MOD_ERR_REALM_DIGEST_MISMATCH)),
				{}, verify_realm_result, String(verify_realm_result.get("message", ""))
			)
		"LIST_REMOTE_REALMS":
			var realms := RemoteRealmDirectoryProvider.list_realms(active_gateway.context.account_id)
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, {"realms": realms}, "protocol.gateway.list_realms_ok"
			)
		# 分派 MOD 工作台打包、安装、删除与清单更新动作
		"CREATE_MOD_PACK":
			return _wrap_mod_operation_response(request.request_id, WorldModPackageOpsHelper.create_mod_pack(request_payload))
		"PACK_MOD_KMOD":
			return _wrap_mod_operation_response(request.request_id, WorldModArchiveOpsHelper.pack_mod_kmod(request_payload))
		"INSTALL_MOD_PACK":
			return _wrap_mod_operation_response(request.request_id, WorldModArchiveOpsHelper.install_mod_pack(request_payload))
		"DELETE_MOD_PACK":
			return _wrap_mod_operation_response(request.request_id, WorldModLifecycleHelper.delete_mod_pack(request_payload))
		"UPDATE_MOD_MANIFEST":
			return _wrap_mod_operation_response(request.request_id, WorldModLifecycleHelper.update_mod_manifest(request_payload))
	return null


## 将 MOD 工作台操作结果字典包装为统一协议响应信封
static func _wrap_mod_operation_response(request_id: String, operation_outcome: Dictionary) -> UnifiedResponseEnvelopeDTO:
	var succeeded := bool(operation_outcome.get("success", false))
	if succeeded:
		return UnifiedProtocolFactory.create_ok_with_key(
			request_id, operation_outcome, "protocol.gateway.workbench_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request_id,
		str(operation_outcome.get("error_code", BackendErrorCodes.ERR_MOD_WORKBENCH_OP)),
		{}, operation_outcome, str(operation_outcome.get("message", ""))
	)
