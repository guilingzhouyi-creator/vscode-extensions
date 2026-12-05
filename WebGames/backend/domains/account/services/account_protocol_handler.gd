# ==============================================================================
# 模块归属: 业务领域层 (Domains · 账号与凭据集群 (Account Domain))
# 文件路径: res://backend/domains/account/services/account_protocol_handler.gd
# 架构定位: Domain Protocol Action Handler
# 依赖与触发: 上游: UnifiedProtocolDispatcher | 下游: AuthService, WorldSessionRuntimeService
# 配置与信号: 契约 config/infrastructure/contracts.json
# 职责说明: 承接并解算账号领域客户端协议动作，分发注册、登录、注销与首页视图模型指令。
# 退出语义与设计依据: 卡拉尔领域第一性原理 (Inv-SESSION-VAULT-3)
# ==============================================================================

## AccountProtocolHandler：账号领域客户端协议动作分发处理器
class_name AccountProtocolHandler
extends RefCounted

## 创建世界网关状态机并激活已鉴权会话上下文
static func _activate_gateway_session(account_id: String, session_token: String) -> WorldGatewayFSM:
	var gateway_instance := WorldGatewayFSM.new(account_id)
	WorldSessionRuntimeService.activate_authenticated_session(account_id, session_token, gateway_instance)
	return gateway_instance

## 确保账号仓储已加载并按 ID 查询账号档案
static func _load_account_or_null(account_id: String) -> AccountProfile:
	var repository := AccountRepository.get_instance()
	if repository == null:
		return null
	if not repository.is_loaded():
		repository.load_all()
	return repository.find_by_id(account_id)

## 分发处理账号领域客户端协议请求（注册、登录、游客登录、角色槽位查询/清理、注销与首页视图模型）
static func dispatch(request: ClientRequestEnvelopeDTO, _gateway: WorldGatewayFSM) -> UnifiedResponseEnvelopeDTO:
	var request_payload: Dictionary = request.payload if request.payload is Dictionary else {}
	match request.action_type:
		AccountProtocol.ACTION_REGISTER_ACCOUNT:
			return _dispatch_register(request.request_id, request_payload)
		AccountProtocol.ACTION_LOGIN_LOCAL, AccountProtocol.ACTION_LOGIN_COMPOSITE:
			return _dispatch_login(request.request_id, request.action_type, request_payload)
		AccountProtocol.ACTION_LOGIN_GUEST:
			return _dispatch_guest_login(request.request_id, request_payload)
		AccountProtocol.ACTION_LIST_CHARACTERS:
			return _dispatch_list_characters(request.request_id, request.account_id, request_payload)
		AccountProtocol.ACTION_CLEAR_SLOT:
			return _dispatch_clear_slot(request.request_id, request.account_id, request_payload)
		AccountProtocol.ACTION_LOGOUT_ACCOUNT:
			return _dispatch_logout(request.request_id, request.session_token, request.account_id, request_payload)
		AccountProtocol.ACTION_GET_ACCOUNT_HOME_VIEW_MODEL:
			var home_view_model := AccountHomeViewModelBuilder.build_account_home_view_model(
				request.session_token, str(request_payload.get("locale", ""))
			)
			return UnifiedProtocolFactory.create_ok_with_key(
				request.request_id, home_view_model, "protocol.account.home_vm_ok"
			)

	return UnifiedProtocolFactory.create_unhandled_action_response(request.request_id, request.action_type)

## 分发处理账号注册（含可选注册后自动登录建链）
static func _dispatch_register(request_id: String, request_payload: Dictionary) -> UnifiedResponseEnvelopeDTO:
	# 1. 构造注册请求 DTO
	var register_request := AccountRegistrationDTO.Request.new()
	register_request.username = str(request_payload.get("username", ""))
	register_request.password_plain = str(request_payload.get("password_plain", ""))
	register_request.device_fingerprint = str(request_payload.get("device_fingerprint", ""))
	# 2. 按 auto_login 标志分流注册并自动登录或仅注册返回
	if bool(request_payload.get("auto_login", false)):
		var auth_result := AuthService.register_and_login(register_request, true)
		if bool(auth_result.get("success", false)):
			var registered_account_id := String(auth_result.get("account_id", ""))
			_activate_gateway_session(registered_account_id, String(auth_result.get("session_token", "")))
			var registered_account := _load_account_or_null(registered_account_id)
			auth_result["character_slots"] = AccountSlotBindingSolver.to_frontend_character_slots(registered_account) if registered_account != null else []
			auth_result["world_state_ref"] = registered_account.world_state_ref if registered_account != null else ""
			return UnifiedProtocolFactory.create_ok_with_key(
				request_id, auth_result, "protocol.account.register_ok"
			)
		return UnifiedProtocolFactory.create_error_from_code(
			request_id,
			String(auth_result.get("error_code", BackendErrorCodes.ERR_REGISTER_FAILED)),
			{}, auth_result, GameConfig.resolve_i18n_text("protocol.account.register_fail")
		)
	var register_response := AuthService.register_account(register_request)
	if register_response.success:
		return UnifiedProtocolFactory.create_ok_with_key(
			request_id, register_response.to_dto(), "protocol.account.register_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request_id, register_response.error_code, {}, register_response.to_dto(),
		GameConfig.resolve_i18n_text("protocol.account.register_fail")
	)

## 分发处理本地账号登录或复合鉴权请求
static func _dispatch_login(request_id: String, action_type: String, request_payload: Dictionary) -> UnifiedResponseEnvelopeDTO:
	var composite_request := AccountCompositeAuthDTO.Request.new()
	composite_request.username = str(request_payload.get("username", ""))
	composite_request.password_plain = str(request_payload.get("password_plain", ""))
	composite_request.device_fingerprint = str(request_payload.get("device_fingerprint", ""))
	var default_mode := AccountCompositeAuthDTO.MODE_LOGIN_ONLY if action_type == AccountProtocol.ACTION_LOGIN_LOCAL else AccountCompositeAuthDTO.MODE_AUTO
	composite_request.action_mode = str(request_payload.get("action_mode", default_mode))
	var auth_response := AuthService.composite_authenticate(composite_request)
	if auth_response.success:
		_activate_gateway_session(auth_response.account_id, auth_response.session_token)
	var response_payload := auth_response.to_dto()
	var login_account := _load_account_or_null(auth_response.account_id) if auth_response.success else null
	response_payload["character_slots"] = AccountSlotBindingSolver.to_frontend_character_slots(login_account) if login_account != null else []
	var session_metadata := AuthService.get_session_masked_metadata(auth_response.session_token)
	response_payload["masked_token_prefix"] = String(session_metadata.get("token_prefix", ""))
	response_payload["has_masked_token"] = bool(session_metadata.get("has_masked_token", false))
	if auth_response.success:
		return UnifiedProtocolFactory.create_ok_with_key(
			request_id, response_payload, "protocol.account.login_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request_id, auth_response.error_code, {}, response_payload,
		GameConfig.resolve_i18n_text("protocol.account.login_fail")
	)

## 分发处理游客快速登录与会话签发
static func _dispatch_guest_login(request_id: String, request_payload: Dictionary) -> UnifiedResponseEnvelopeDTO:
	# 1. 创建游客账号并持久化至本地账号仓储
	var device_fingerprint := str(request_payload.get("device_fingerprint", ""))
	var guest_account := AuthService.create_guest_account(device_fingerprint)
	var guest_repository := AccountRepository.get_instance()
	if guest_repository != null:
		if not guest_repository.is_loaded():
			guest_repository.load_all()
		guest_repository.save_account(guest_account)
	# 2. 执行游客免密鉴权并激活网关会话
	var guest_password := GameConfig.get_string(AuthService.DOMAIN_ACCOUNT_CONFIG, "auth/guest_password", "GUEST_NO_PASS")
	var auth_result := AuthService.authenticate_local(guest_account.username, guest_password, guest_account, device_fingerprint)
	if bool(auth_result.get("success", false)):
		_activate_gateway_session(guest_account.account_id, String(auth_result.get("token", "")))
	# 3. 组装游客登录响应载荷并返回统一信封
	var guest_payload := {
		"success": bool(auth_result.get("success", false)),
		"account_id": guest_account.account_id,
		"username": guest_account.username,
		"is_guest_mode": true,
		"session_token": String(auth_result.get("token", "")),
		"world_state_ref": guest_account.world_state_ref,
		"save_slot_summaries": {}
	}
	if bool(guest_payload["success"]):
		return UnifiedProtocolFactory.create_ok_with_key(
			request_id, guest_payload, "protocol.account.guest_login_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request_id,
		String(auth_result.get("code", BackendErrorCodes.ERR_GUEST_LOGIN_FAILED)),
		{}, guest_payload, GameConfig.resolve_i18n_text("protocol.account.guest_login_fail")
	)

## 分发处理账号下角色槽位列表查询请求
static func _dispatch_list_characters(request_id: String, request_account_id: String, request_payload: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if str(request_payload.get("account_id", request_account_id)) != request_account_id:
		return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_UNAUTHORIZED)
	var listed_account := _load_account_or_null(request_account_id)
	var slots := AccountSlotBindingSolver.to_frontend_character_slots(listed_account) if listed_account != null else []
	var list_payload := {"account_id": request_account_id, "characters": slots}
	if listed_account != null:
		return UnifiedProtocolFactory.create_ok_with_key(
			request_id, list_payload, "protocol.account.list_characters_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request_id, BackendErrorCodes.ERR_ACCOUNT_NOT_FOUND, {}, list_payload
	)

## 分发处理指定角色槽位解绑清理请求
static func _dispatch_clear_slot(request_id: String, request_account_id: String, request_payload: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if str(request_payload.get("account_id", request_account_id)) != request_account_id:
		return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_UNAUTHORIZED)
	var clear_slot_id := str(request_payload.get("slot_id", ""))
	if not clear_slot_id.is_empty() and WorldSessionRuntimeService.has_active_world() \
		and WorldSessionRuntimeService.get_active_account_id() == request_account_id \
		and WorldSessionRuntimeService.get_active_slot_id() == clear_slot_id:
		return UnifiedProtocolFactory.create_error_from_code(
			request_id, BackendErrorCodes.ERR_DELETE_WHILE_ACTIVE, {}, {"slot_id": clear_slot_id}
		)
	var clear_account := _load_account_or_null(request_account_id)
	if clear_account == null:
		return UnifiedProtocolFactory.create_error_from_code(
			request_id, BackendErrorCodes.ERR_ACCOUNT_NOT_FOUND
		)
	var clear_result := AccountSlotBindingSolver.clear_slot(clear_account, clear_slot_id)
	if bool(clear_result.get("success", false)):
		var active_gateway := WorldSessionRuntimeService.get_gateway() as WorldGatewayFSM
		if active_gateway != null and active_gateway.context != null \
			and active_gateway.context.account_id == request_account_id \
			and active_gateway.context.selected_slot_id == clear_slot_id:
			active_gateway.context.selected_slot_id = ""
			active_gateway.context.active_character_id = ""
			active_gateway.context.is_first_time_creation = false
		return UnifiedProtocolFactory.create_ok_with_key(
			request_id, clear_result, "protocol.account.clear_slot_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request_id,
		String(clear_result.get("error_code", BackendErrorCodes.ERR_CLEAR_SLOT_FAILED)),
		{}, clear_result, GameConfig.resolve_i18n_text("protocol.account.clear_slot_fail")
	)

## 分发处理账号注销、释放网关与人类控制租约并回传首页视图模型
static func _dispatch_logout(
	request_id: String,
	session_token: String,
	request_account_id: String,
	request_payload: Dictionary
) -> UnifiedResponseEnvelopeDTO:
	var token_validation := AuthService.validate_token(session_token, request_account_id)
	if bool(token_validation.get("success", false)):
		var save_result := GameLifecycleService.save_before_account_exit()
		if not bool(save_result.get("success", false)):
			return UnifiedProtocolFactory.create_error_from_code(
				request_id, str(save_result.get("error_code", BackendErrorCodes.ERR_SAVE_FAILED)), {},
				{"failed_stage": "flush_saves", "retryable": true}
			)
	var logout_result := AuthService.logout_session(session_token, request_account_id)
	var is_logout_succeeded := bool(logout_result.get("success", false))
	if is_logout_succeeded:
		var active_gateway := WorldSessionRuntimeService.get_gateway() as WorldGatewayFSM
		if active_gateway != null:
			active_gateway.logout()
		WorldSessionRuntimeService.revoke_account_session()
		HumanControlLeaseManager.release_lease()
		var lifecycle_fsm: Variant = GameLifecycleManager.get_instance()
		if lifecycle_fsm != null and int(lifecycle_fsm.get_current_phase()) == GameLifecycleModel.LifecyclePhase.PAUSED:
			GameLifecycleService.set_paused_state(false, "LOGOUT_ACCOUNT")
	var home_view_model := AccountHomeViewModelBuilder.build_account_home_view_model("", str(request_payload.get("locale", "")))
	logout_result["account_home_vm"] = home_view_model
	if is_logout_succeeded:
		return UnifiedProtocolFactory.create_ok_with_key(
			request_id, logout_result, "protocol.account.logout_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request_id,
		String(logout_result.get("error_code", BackendErrorCodes.ERR_LOGOUT_FAILED)),
		{}, logout_result, GameConfig.resolve_i18n_text("protocol.account.logout_fail")
	)
