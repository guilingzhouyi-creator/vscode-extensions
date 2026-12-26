# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群)
# 文件路径: res://backend/domains/world_state/services/esc_menu_backend_service.gd
# 架构定位: Domain Service / Facade Orchestrator
# 依赖与触发: 上游: UnifiedProtocolDispatcher | 下游: SaveReadinessGuard, SaveDataAccessLayer,
# WorldGatewayFSM, GameLifecycleService
# 职责说明: 集中处理 ESC 菜单各类操作（状态检测、安全存档、退回世界网关重置清理、退出桌面）
# 退出语义与设计依据: 业务服务类；设计依据: 卡拉尔事务级网关重置清理与停机安全契约 (Inv-TRANSACTIONAL-GATEWAY-SCRUB-2)
# ==============================================================================

## EscMenuBackendService：ESC 菜单后端领域服务，提供系统菜单请求处理与事务级状态流转
class_name EscMenuBackendService
extends RefCounted

const DOMAIN_WORLD_STATE_CONFIG: String = GameConfigTables.DOMAINS_WORLD_STATE

## 处理用户触发 ESC 快捷菜单时的动作路由
static func handle_esc_action(request: ClientRequestEnvelopeDTO, gateway: WorldGatewayFSM = null) -> UnifiedResponseEnvelopeDTO:
	# 1. 校验请求信封非空
	if request == null:
		return UnifiedProtocolFactory.create_error_from_code(
			"", BackendErrorCodes.ERR_NULL_REQUEST
		)

	# 2. 按 ESC 动作类型路由至对应子处理器
	match request.action_type:
		EscMenuProtocol.ACTION_GET_MENU_STATE:
			return _handle_esc_get_menu_state(request, gateway)
		EscMenuProtocol.ACTION_QUERY_READINESS:
			return _handle_esc_query_readiness(request)
		EscMenuProtocol.ACTION_SAVE_GAME:
			return _handle_esc_save_game(request, gateway)
		EscMenuProtocol.ACTION_EXIT_TO_GATEWAY:
			return _handle_esc_exit_to_gateway(request, gateway)
		EscMenuProtocol.ACTION_QUIT_GAME:
			return _handle_esc_quit_game(request, gateway)
		EscMenuProtocol.ACTION_PAUSE_GAME:
			return _handle_esc_pause_resume(request, true)
		EscMenuProtocol.ACTION_RESUME_GAME:
			return _handle_esc_pause_resume(request, false)
		EscMenuProtocol.ACTION_APPLY_SETTINGS:
			return GameSettingsProtocolHandler.dispatch(request)

	return UnifiedProtocolFactory.create_error_from_code(
		request.request_id,
		BackendErrorCodes.ERR_INVALID_ESC_ACTION,
		{"action_type": request.action_type}
	)

## 使用活跃世界的权威状态评估守卫，保留无世界时的预览查询
static func _evaluate_request_readiness(request: ClientRequestEnvelopeDTO, runtime_state: Dictionary) -> Dictionary:
	var readiness_source := runtime_state if bool(runtime_state.get("world_active", false)) else request.payload
	var is_in_combat: bool = bool(readiness_source.get("in_combat", false))
	var is_in_cutscene: bool = bool(readiness_source.get("in_cutscene", false))
	var is_dead: bool = bool(readiness_source.get("is_dead", false))
	return SaveReadinessGuard.evaluate_save_readiness(is_in_combat, is_in_cutscene, is_dead)

## 构建 ESC 菜单当前就绪度、有效槽位与 HUD 摘要快照响应
static func _handle_esc_get_menu_state(request: ClientRequestEnvelopeDTO, gateway: WorldGatewayFSM) -> UnifiedResponseEnvelopeDTO:
	var runtime_state := WorldSessionRuntimeService.get_esc_menu_state()
	var readiness := _evaluate_request_readiness(request, runtime_state)
	var menu_state_payload := runtime_state.duplicate(true)
	menu_state_payload["readiness"] = readiness
	menu_state_payload["can_save"] = bool(readiness.get("is_ready", false))
	menu_state_payload["can_exit"] = bool(readiness.get("can_exit", true))
	menu_state_payload["blocked_reason"] = str(readiness.get("blocked_reason", ""))
	menu_state_payload["blocked_error_code"] = str(readiness.get("error_code", ""))
	menu_state_payload["reason_narrative_key"] = str(readiness.get("reason_narrative_key", ""))
	menu_state_payload["effective_slot_id"] = _resolve_effective_slot_id(request, gateway)
	if bool(runtime_state.get("world_active", false)):
		var live_snapshot := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
		menu_state_payload["hud_summary"] = {
			"character_id": live_snapshot.character_id,
			"character_name": live_snapshot.character_name,
			"level": live_snapshot.level,
			"current_location_id": live_snapshot.current_location_id,
			"wallet_gold": live_snapshot.wallet_gold,
			"mode_features": live_snapshot.mode_features.to_dto() if live_snapshot.mode_features != null else {}
		}
	return UnifiedProtocolFactory.create_ok_with_key(
		request.request_id, menu_state_payload, "protocol.esc.menu_state_ok"
	)

## 查询当前 ESC 存盘与退出就绪度评估结果
static func _handle_esc_query_readiness(request: ClientRequestEnvelopeDTO) -> UnifiedResponseEnvelopeDTO:
	var runtime_state := WorldSessionRuntimeService.get_esc_menu_state()
	var readiness := _evaluate_request_readiness(request, runtime_state)
	return UnifiedProtocolFactory.create_ok_with_key(
		request.request_id, readiness, "protocol.esc.readiness_ok"
	)

## 校验目标槽位存档路径与游戏模式存储策略的安全性
static func _validate_save_path_safety(
	request: ClientRequestEnvelopeDTO,
	gateway: WorldGatewayFSM,
	slot_id: String,
	should_use_request_mode: bool
) -> UnifiedResponseEnvelopeDTO:
	var has_gateway_mode: bool = (gateway != null and gateway.context != null and gateway.context.selected_mode != WorldGatewayModel.GameMode.UNSELECTED)
	var gateway_mode: int = int(gateway.context.selected_mode) if has_gateway_mode else WorldGatewayModel.GameMode.SINGLE_PLAYER
	var game_mode: int = int(request.payload.get("game_mode", gateway_mode)) if should_use_request_mode else gateway_mode
	var vault_prefix := GameConfig.get_string(DOMAIN_WORLD_STATE_CONFIG, "storage/offline_vault_prefix", BackendPathConstants.DIR_OFFLINE_VAULT)
	var slot_file_path := vault_prefix + slot_id.to_lower() + ".sav"
	var path_safety := SaveReadinessGuard.evaluate_storage_path_safety(slot_file_path, game_mode)
	if not bool(path_safety.get("safe", false)):
		return UnifiedProtocolFactory.create_error_from_code(
			request.request_id, BackendErrorCodes.ERR_STORAGE_UNSAFE, {}, path_safety
		)
	return null

## 处理 ESC 菜单主动存盘请求：守卫校验、路径安全检查与多域快照落盘
static func _handle_esc_save_game(request: ClientRequestEnvelopeDTO, gateway: WorldGatewayFSM) -> UnifiedResponseEnvelopeDTO:
	# 1. 校验战斗/过场/死亡守卫、目标槽位与路径安全性
	var runtime_state := WorldSessionRuntimeService.get_esc_menu_state()
	var readiness := _evaluate_request_readiness(request, runtime_state)
	if not bool(readiness.get("is_ready", false)):
		return UnifiedProtocolFactory.create_error_from_code(
			request.request_id, BackendErrorCodes.ERR_SAVE_GUARD_BLOCKED, {}, readiness
		)

	var slot_id := _resolve_effective_slot_id(request, gateway)
	if slot_id.is_empty():
		return UnifiedProtocolFactory.create_error_from_code(
			request.request_id, BackendErrorCodes.ERR_UNBOUND_SAVE_SLOT
		)

	var unsafe_response := _validate_save_path_safety(request, gateway, slot_id, true)
	if unsafe_response != null:
		return unsafe_response

	# 2. 解析完整存盘载荷并阻断空载荷覆盖已有全量多域存档
	var save_payload := _resolve_save_payload(request)
	if save_payload.is_empty():
		var incomplete_save_error_code := GameConfig.get_string(DOMAIN_WORLD_STATE_CONFIG, "esc_menu/errors/incomplete_save_blocked", BackendErrorCodes.ERR_INCOMPLETE_SAVE_BLOCKED)
		if bool(request.payload.get("strict_full_save", false)) or _has_existing_full_domain_save(slot_id):
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id, incomplete_save_error_code, {}, {"slot_id": slot_id}
			)
		save_payload = {
			"slot_id": slot_id,
			"saved_at": int(Time.get_unix_time_from_system())
		}

	# 3. 执行存盘并在成功后清除世界脏标记、同步账号槽位封面元数据
	var save_outcome := SaveDataAccessLayer.save_game(WorldSessionRuntimeService.resolve_save_slot_name(slot_id), save_payload)
	var is_save_success := bool(save_outcome.get("success", false))
	if is_save_success:
		WorldSessionRuntimeService.clear_world_dirty()
		_sync_account_slot_cover_after_save(request.account_id, gateway, slot_id, save_outcome)
		return UnifiedProtocolFactory.create_ok_with_key(
			request.request_id, save_outcome, "protocol.esc.save_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request.request_id,
		str(save_outcome.get("error_code", BackendErrorCodes.ERR_SAVE_FAILED)),
		{}, save_outcome, str(save_outcome.get("message", ""))
	)

## 执行退出世界前的可选自动存盘流程并返回错误包或保存结果
static func _run_pre_exit_autosave(request: ClientRequestEnvelopeDTO, gateway: WorldGatewayFSM, slot_id: String) -> Dictionary:
	# 1. 检查是否启用自动存盘与未绑定槽位跳过策略
	var runtime_state := WorldSessionRuntimeService.get_esc_menu_state()
	var requires_save := bool(runtime_state.get("world_active", false)) \
		and bool(runtime_state.get("dirty_pending", false))
	if not requires_save and not bool(request.payload.get("auto_save", true)):
		return {"error_response": null, "should_skip_unbound": false, "save_outcome": {}}
	var is_strict_auto_save := bool(request.payload.get("strict_auto_save", false)) or not slot_id.is_empty()
	if not is_strict_auto_save:
		return {"error_response": null, "should_skip_unbound": true, "save_outcome": {}}
	var incomplete_code := GameConfig.get_string(DOMAIN_WORLD_STATE_CONFIG, "esc_menu/errors/incomplete_save_blocked", BackendErrorCodes.ERR_INCOMPLETE_SAVE_BLOCKED)
	if slot_id.is_empty():
		return {
			"error_response": UnifiedProtocolFactory.create_error_from_code(request.request_id, incomplete_code),
			"should_skip_unbound": false, "save_outcome": {}
		}
	# 2. 校验存储路径安全性并解析有效存盘载荷
	var unsafe_response := _validate_save_path_safety(request, gateway, slot_id, false)
	if unsafe_response != null:
		return {"error_response": unsafe_response, "should_skip_unbound": false, "save_outcome": {}}
	var auto_save_payload := _resolve_save_payload(request)
	if auto_save_payload.is_empty():
		if bool(request.payload.get("allow_skip_unsaved_exit", false)):
			return {"error_response": null, "should_skip_unbound": true, "save_outcome": {}}
		return {
			"error_response": UnifiedProtocolFactory.create_error_from_code(request.request_id, incomplete_code, {}, {"slot_id": slot_id}),
			"should_skip_unbound": false, "save_outcome": {}
		}
	# 3. 提交自动存盘并在成功后清除脏数据标记
	var save_outcome := SaveDataAccessLayer.save_game(WorldSessionRuntimeService.resolve_save_slot_name(slot_id), auto_save_payload)
	if not bool(save_outcome.get("success", false)):
		var flush_code := GameConfig.get_string(DOMAIN_WORLD_STATE_CONFIG, "esc_menu/errors/save_flush_failed", BackendErrorCodes.ERR_SAVE_FLUSH_FAILED)
		return {
			"error_response": UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				String(save_outcome.get("error_code", flush_code)),
				{}, save_outcome, str(save_outcome.get("message", ""))
			),
			"should_skip_unbound": false, "save_outcome": save_outcome
		}
	WorldSessionRuntimeService.clear_world_dirty()
	_sync_account_slot_cover_after_save(request.account_id, gateway, slot_id, save_outcome)
	return {"error_response": null, "should_skip_unbound": false, "save_outcome": save_outcome}

## 处理退出世界返回网关菜单请求：就绪度校验、退前自动存盘与会话清理
static func _handle_esc_exit_to_gateway(request: ClientRequestEnvelopeDTO, gateway: WorldGatewayFSM) -> UnifiedResponseEnvelopeDTO:
	# 1. 校验网关绑定与退出守卫条件
	if gateway == null:
		return UnifiedProtocolFactory.create_error_from_code(
			request.request_id, BackendErrorCodes.ERR_GATEWAY_NOT_BOUND
		)

	var runtime_state := WorldSessionRuntimeService.get_esc_menu_state()
	var readiness := _evaluate_request_readiness(request, runtime_state)
	if not bool(readiness.get("can_exit", true)):
		return UnifiedProtocolFactory.create_error_from_code(
			request.request_id,
			str(readiness.get("error_code", BackendErrorCodes.ERR_SAVE_GUARD_BLOCKED)),
			{}, readiness
		)

	# 2. 执行退前自动存盘并在失败时中止退出
	var slot_id := _resolve_effective_slot_id(request, gateway)
	var autosave_step := _run_pre_exit_autosave(request, gateway, slot_id)
	var save_error_response: UnifiedResponseEnvelopeDTO = autosave_step.get("error_response", null)
	if save_error_response != null:
		return save_error_response
	var should_skip_unbound := bool(autosave_step.get("should_skip_unbound", false))
	var save_outcome: Dictionary = autosave_step.get("save_outcome", {}) as Dictionary

	# 3. 迁移网关状态机、注销世界会话、解除暂停与控制租约
	var scrub_outcome := gateway.exit_to_gateway()
	var is_scrub_succeeded := bool(scrub_outcome.get("success", false))
	if is_scrub_succeeded:
		WorldSessionRuntimeService.deactivate_world_session()
		var lifecycle_fsm: Variant = GameLifecycleManager.get_instance()
		if lifecycle_fsm != null and int(lifecycle_fsm.get_current_phase()) == GameLifecycleModel.LifecyclePhase.PAUSED:
			GameLifecycleService.set_paused_state(false, "ESC_EXIT_TO_GATEWAY")
		HumanControlLeaseManager.release_lease()
	if should_skip_unbound:
		scrub_outcome["auto_save_skipped_unbound_slot"] = true
	if not save_outcome.is_empty():
		scrub_outcome["save_result"] = save_outcome
	if is_scrub_succeeded:
		return UnifiedProtocolFactory.create_ok_with_key(
			request.request_id, scrub_outcome, "protocol.esc.exit_to_gateway_ok"
		)
	var scrub_error_code := String(scrub_outcome.get("error_code", BackendErrorCodes.ERR_EXIT_GATEWAY_FAILED))
	return UnifiedProtocolFactory.create_error_from_code(
		request.request_id, scrub_error_code, {}, scrub_outcome, String(scrub_outcome.get("message", ""))
	)

## 处理 ESC 菜单退出桌面请求：就绪度与路径守卫、构建停机请求并执行优雅停机链路
static func _handle_esc_quit_game(request: ClientRequestEnvelopeDTO, gateway: WorldGatewayFSM) -> UnifiedResponseEnvelopeDTO:
	var runtime_state := WorldSessionRuntimeService.get_esc_menu_state()
	var slot_id := WorldSessionRuntimeService.get_active_slot_id()
	if bool(runtime_state.get("world_active", false)) or bool(request.payload.get("save_before_quit", true)):
		var readiness := _evaluate_request_readiness(request, runtime_state)
		if not bool(readiness.get("can_exit", true)):
			return UnifiedProtocolFactory.create_error_from_code(
				request.request_id,
				str(readiness.get("error_code", BackendErrorCodes.ERR_SAVE_GUARD_BLOCKED)),
				{}, readiness
			)
		if not slot_id.is_empty():
			var unsafe_response := _validate_save_path_safety(request, gateway, slot_id, false)
			if unsafe_response != null:
				return unsafe_response

	var pre_shutdown_snapshot: AuthoritativeHudSnapshotDTO = WorldSessionRuntimeService.pull_authoritative_hud_snapshot() if WorldSessionRuntimeService.has_active_world() else null
	var shutdown_request := GameLifecycleService.build_shutdown_request(
		request,
		GameLifecycleModel.ExitReason.USER_DESKTOP_QUIT
	)

	var shutdown_response := GameLifecycleService.execute_graceful_shutdown(shutdown_request)
	var is_shutdown_success: bool = bool(shutdown_response != null and shutdown_response.success)
	if is_shutdown_success:
		if shutdown_response.is_save_completed and not slot_id.is_empty():
			_sync_account_slot_cover_after_save(request.account_id, gateway, slot_id, {}, pre_shutdown_snapshot)
		HumanControlLeaseManager.release_lease()
	var shutdown_payload: Dictionary = (shutdown_response.to_dto() as Dictionary) if shutdown_response != null else {}
	if is_shutdown_success:
		return UnifiedProtocolFactory.create_ok_with_key(
			request.request_id, shutdown_payload, "protocol.esc.quit_game_ok"
		)
	var error_code: String = str(shutdown_response.error_code) if shutdown_response != null else BackendErrorCodes.ERR_SHUTDOWN_FAILED
	return UnifiedProtocolFactory.create_error_from_code(
		request.request_id, error_code, {}, shutdown_payload
	)

## 存盘成功后同步更新账号仓储中对应槽位的封面时间、位置、货币与等级元数据
static func _sync_account_slot_cover_after_save(
	request_account_id: String,
	gateway: WorldGatewayFSM,
	slot_id: String,
	save_outcome: Dictionary,
	pre_captured_snapshot: AuthoritativeHudSnapshotDTO = null
) -> void:
	if slot_id.is_empty():
		return
	var effective_account_id := request_account_id
	if effective_account_id.is_empty() and gateway != null and gateway.context != null:
		effective_account_id = gateway.context.account_id
	if effective_account_id.is_empty():
		effective_account_id = WorldSessionRuntimeService.get_active_account_id()
	if effective_account_id.is_empty():
		return
	var repository := AccountRepository.get_instance()
	if repository == null:
		return
	if not repository.is_loaded():
		repository.load_all()
	var account := repository.find_by_id(effective_account_id)
	if account == null or not account.save_slot_summaries.has(slot_id):
		return
	var slot_summary: SaveSlotDTO = account.save_slot_summaries[slot_id]
	if slot_summary == null:
		return
	var live_snapshot: AuthoritativeHudSnapshotDTO = pre_captured_snapshot
	if live_snapshot == null and WorldSessionRuntimeService.has_active_world():
		live_snapshot = WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	slot_summary.last_saved_time_utc = int(Time.get_unix_time_from_system())
	var saved_hash := str(save_outcome.get("sha256", ""))
	if not saved_hash.is_empty():
		slot_summary.save_file_sha256 = saved_hash
	if live_snapshot != null:
		_apply_live_hud_to_slot_cover(slot_summary, live_snapshot)
	repository.save_account(account)

## 将实时 HUD 快照关键指标回填到账号槽位封面 DTO 与角色本体档案
static func _apply_live_hud_to_slot_cover(slot_summary: SaveSlotDTO, live_snapshot: AuthoritativeHudSnapshotDTO) -> void:
	if not live_snapshot.character_name.is_empty():
		slot_summary.character_name = live_snapshot.character_name
	if not live_snapshot.current_location_id.is_empty():
		slot_summary.current_location_name = live_snapshot.current_location_id
	var profile: CharacterProfile = slot_summary.character_profile
	if profile == null:
		return
	profile.personal_resources["gold"] = live_snapshot.wallet_gold
	var wallet_entry: Variant = profile.personal_resources.get("wallet", null)
	if wallet_entry is Dictionary:
		var wallet_balances: Dictionary = wallet_entry as Dictionary
		wallet_balances["gold"] = live_snapshot.wallet_gold
		wallet_balances["mana_monocrystals"] = live_snapshot.wallet_mana_monocrystals
	profile.growth_state["level"] = live_snapshot.level
	if not live_snapshot.attribute_levels.is_empty():
		profile.attributes = live_snapshot.attribute_levels.duplicate()

## 切换游戏暂停或恢复运行状态
static func _handle_esc_pause_resume(request: ClientRequestEnvelopeDTO, is_paused: bool) -> UnifiedResponseEnvelopeDTO:
	var pause_result := GameLifecycleService.set_paused_state(is_paused, "ESC_MENU")
	var is_pause_succeeded := bool(pause_result.get("success", false))
	if is_pause_succeeded:
		return UnifiedProtocolFactory.create_ok_with_key(
			request.request_id, pause_result, "protocol.esc.pause_ok"
		)
	return UnifiedProtocolFactory.create_error_from_code(
		request.request_id,
		String(pause_result.get("error_code", BackendErrorCodes.ERR_PAUSE_TRANSITION)),
		{}, pause_result
	)

## 按请求载荷、网关上下文与运行时活跃会话优先级解析目标槽位 ID
static func _resolve_effective_slot_id(request: ClientRequestEnvelopeDTO, gateway: WorldGatewayFSM) -> String:
	if WorldSessionRuntimeService.has_active_world():
		return WorldSessionRuntimeService.get_active_slot_id()
	var explicit_slot_id := str(request.payload.get("slot_id", ""))
	if not explicit_slot_id.is_empty():
		return explicit_slot_id
	if gateway != null and gateway.context != null and not gateway.context.selected_slot_id.is_empty():
		return gateway.context.selected_slot_id
	return WorldSessionRuntimeService.get_active_slot_id()

## 按请求载荷、数据访问层与运行时多域组装顺序解析待存盘快照
static func _resolve_save_payload(request: ClientRequestEnvelopeDTO) -> Dictionary:
	if not WorldSessionRuntimeService.has_active_world():
		var raw_game_payload: Variant = request.payload.get("game_data", null)
		if raw_game_payload is Dictionary and not (raw_game_payload as Dictionary).is_empty():
			return (raw_game_payload as Dictionary).duplicate(true)
	var built_payload := SaveDataAccessLayer.build_save_payload()
	if built_payload.get("data", {}) is Dictionary and not (built_payload["data"] as Dictionary).is_empty():
		return built_payload
	if WorldSessionRuntimeService.has_active_world():
		var runtime_save_payload := WorldSessionRuntimeService.assemble_runtime_save_payload()
		if runtime_save_payload.get("data", {}) is Dictionary and not (runtime_save_payload["data"] as Dictionary).is_empty():
			return runtime_save_payload
	return {}

## 检查目标槽位磁盘中是否已存在完整多域存档数据
static func _has_existing_full_domain_save(slot_id: String) -> bool:
	if slot_id.is_empty():
		return false
	var load_outcome := SaveDataAccessLayer.load_game(WorldSessionRuntimeService.resolve_save_slot_name(slot_id))
	if not bool(load_outcome.get("success", false)):
		return false
	var raw_payload: Variant = load_outcome.get("data", null)
	if not raw_payload is Dictionary:
		return false
	var save_dictionary: Dictionary = raw_payload as Dictionary
	for domain_key in save_dictionary.keys():
		if domain_key != "slot_id" and domain_key != "saved_at" and domain_key != "account_id":
			return true
	return false
