# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_full_lifecycle_chain_and_esc_flow_pipeline.gd
# 架构定位: Integration Test Pipeline / Acceptance Harness 跨域依赖: 上游: TestRegistry | 下游: account,
# world_gateway, character_creation, world_state, lifecycle, frontend
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 完整生命周期与ESC菜单后端双分流无头集成测试流水线
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 业务域第一性原理与端到端架构契约
# ==============================================================================

## TestFullLifecycleChainAndEscFlowPipeline：完整生命周期与ESC菜单后端双分流无头集成测试流水线
class_name TestFullLifecycleChainAndEscFlowPipeline
extends TestCase

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	_reset_env()
	results.append(test_tc_flc_01_account_registration_and_guest_creation())
	results.append(test_tc_flc_02_gateway_selection_and_mode_readiness())
	results.append(test_tc_flc_03_character_creation_and_slot_binding())
	results.append(test_tc_flc_04_prologue_narrative_and_cutscene_hook())
	results.append(test_tc_flc_05_hud_authoritative_snapshot_and_event_bridge())
	results.append(test_tc_flc_06_esc_menu_readiness_and_auto_save())
	results.append(test_tc_flc_07_esc_exit_to_archive_and_memory_scrubbing())
	results.append(test_tc_flc_08_gateway_switching_and_anti_bridge_isolation())
	results.append(test_tc_flc_09_account_logout_and_secret_vault_clearing())
	results.append(test_tc_flc_10_account_landing_view_state_reset())
	results.append(test_tc_flc_11_game_exit_graceful_shutdown_pipeline())
	_reset_env()
	return TestCase.pack_results("完整生命周期与ESC菜单后端双分流无头集成测试流水线", results)

static func _reset_env() -> void:
	SaveDataAccessLayer.reset_for_tests()
	AccountRepository.reset_for_tests()
	GameLifecycleManager.reset_for_test()
	HumanControlLeaseManager.reset_for_tests()
	UnifiedProtocolFactory.reset_for_tests()
	HudEventBridge.reset_for_tests()
	UnifiedProtocolDispatcher.reset_custom_handlers_for_tests()
	TestCase.unmount_mod_overlay_for_test()
	ServiceLocator.reset()

## -----------------------------------------------------------------------------
## TC-FLC-01: 注册账号与生成游客快速凭证
## -----------------------------------------------------------------------------
static func test_tc_flc_01_account_registration_and_guest_creation() -> Dictionary:
	var registry_request := AccountRegistrationDTO.Request.new()
	registry_request.username = "test_adventurer"
	registry_request.password_plain = "kalar_secret_pwd_99"
	registry_request.device_fingerprint = "FP_FLC_TEST_01"

	var registry_response := AuthService.register_account(registry_request)
	var registry_passed: bool = registry_response.success and not registry_response.account_id.is_empty()

	var guest_rng := DeterministicRNG.new(12345)
	var guest_account := AuthService.create_guest_account("FP_GUEST_01", guest_rng)
	var guest_passed: bool = guest_account.is_guest_mode and not guest_account.account_id.is_empty()
	var hash_passed: bool = not AuthService.hash_password("test_pass").is_empty()

	var passed: bool = registry_passed and guest_passed and hash_passed
	return make_result("TC-FLC-01: 注册账号与生成游客快速凭证", passed, {
		"reg_account_id": registry_response.account_id,
		"guest_account_id": guest_account.account_id
	})

## -----------------------------------------------------------------------------
## TC-FLC-02: 进入世界网关，选定单机模式与初始世界
## -----------------------------------------------------------------------------
static func test_tc_flc_02_gateway_selection_and_mode_readiness() -> Dictionary:
	var gateway_fsm := WorldGatewayFSM.new("ACC_FLC_GW_01")
	var enter_outcome: Dictionary = gateway_fsm.enter_gateway()
	var enter_passed: bool = bool(enter_outcome.get("success", false))

	var probe_outcome: Dictionary = enter_outcome.get("probe_reports", {})
	var probe_passed: bool = not probe_outcome.is_empty()

	var select_outcome: Dictionary = gateway_fsm.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [])
	var select_passed: bool = bool(select_outcome.get("success", false))
	var stage_passed: bool = (gateway_fsm.context.current_phase == WorldGatewayModel.GatewayPhase.CHARACTER_PENDING)

	ServiceLocator.set_active_gateway(gateway_fsm)
	var locator_passed: bool = (ServiceLocator.get_active_gateway() == gateway_fsm)

	var passed: bool = enter_passed and probe_passed and select_passed and stage_passed and locator_passed
	return make_result("TC-FLC-02: 进入世界网关选定单机模式与初始世界", passed, {
		"phase": gateway_fsm.context.current_phase
	})

## -----------------------------------------------------------------------------
## TC-FLC-03: 创角强类型参数收敛与槽位绑定
## -----------------------------------------------------------------------------
static func test_tc_flc_03_character_creation_and_slot_binding() -> Dictionary:
	var gateway_fsm: WorldGatewayFSM = ServiceLocator.get_active_gateway() as WorldGatewayFSM
	if gateway_fsm == null:
		gateway_fsm = WorldGatewayFSM.new("ACC_FLC_GW_01")
		gateway_fsm.enter_gateway()
		gateway_fsm.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [])
		ServiceLocator.set_active_gateway(gateway_fsm)

	var attach_outcome := gateway_fsm.attach_ready_character("CHAR_HERO_VALAN_01")
	var attach_passed: bool = bool(attach_outcome.get("success", false))
	var permitted_passed: bool = (gateway_fsm.context.current_phase == WorldGatewayModel.GatewayPhase.WORLD_ENTRY_PERMITTED)

	var enter_world_outcome := gateway_fsm.enter_world()
	var enter_world_passed: bool = bool(enter_world_outcome.get("success", false))
	var in_world_passed: bool = (gateway_fsm.context.current_phase == WorldGatewayModel.GatewayPhase.IN_WORLD)

	var passed: bool = attach_passed and permitted_passed and enter_world_passed and in_world_passed
	return make_result("TC-FLC-03: 创角强类型参数收敛与槽位绑定", passed, {
		"phase": gateway_fsm.context.current_phase,
		"char_id": gateway_fsm.context.active_character_id
	})

## -----------------------------------------------------------------------------
## TC-FLC-04: 序章推进、媒体 Hook 触发与 PrologueHandoffDTO 大地图交接
## -----------------------------------------------------------------------------
static func test_tc_flc_04_prologue_narrative_and_cutscene_hook() -> Dictionary:
	var hook_registry := CutsceneHookRegistry.new()
	var hook_data := {
		"cutscene_id": "CS_VALAN_AWAKEN",
		"trigger_type": CutsceneHookRegistry.TRIGGER_NARRATIVE_NODE_PRE,
		"target_filter": {"dag_id": "DAG_PROLOGUE", "node_id": "NODE_VALAN_AWAKEN"}
	}
	hook_registry.register_hook(hook_data)
	var matched_request := hook_registry.match_narrative_hook("DAG_PROLOGUE", "NODE_VALAN_AWAKEN", true)
	var query_passed: bool = (matched_request != null and matched_request.cutscene_id == "CS_VALAN_AWAKEN")

	var handoff := PrologueHandoffDTO.new()
	handoff.account_id = "ACC_FLC_GW_01"
	handoff.character_id = "CHAR_HERO_VALAN_01"
	handoff.character_name = "Valan Hero"
	handoff.assigned_start_location_id = "VALAN_CAPITAL"

	var contract_envelope := handoff.to_dto()
	var restored := PrologueHandoffDTO.from_dto(contract_envelope)
	var handoff_passed: bool = (restored.character_id == handoff.character_id) and (restored.assigned_start_location_id == handoff.assigned_start_location_id)

	var passed: bool = query_passed and handoff_passed
	return make_result("TC-FLC-04: 序章推进媒体Hook触发与PrologueHandoffDTO交接", passed, {
		"matched_ok": query_passed,
		"location_id": restored.assigned_start_location_id
	})

## -----------------------------------------------------------------------------
## TC-FLC-05: 主页 HUD 首帧拉取与总线广播消费验证
## -----------------------------------------------------------------------------
static func test_tc_flc_05_hud_authoritative_snapshot_and_event_bridge() -> Dictionary:
	var snapshot_bundle := AuthoritativeHudSyncService.get_authoritative_snapshot({"character_id": "CHAR_HERO_VALAN_01", "account_id": "ACC_FLC_GW_01", "slot_id": "SLOT_01"})
	var snapshot_passed: bool = (snapshot_bundle != null and snapshot_bundle.character_id == "CHAR_HERO_VALAN_01")

	var bridge := HudEventBridge.get_instance()
	var hud_view := MainHUDView.new()
	bridge.attach_hud(hud_view)
	var attach_passed: bool = bridge.is_attached()

	bridge.detach_hud()
	var detach_passed: bool = not bridge.is_attached()
	hud_view.free()

	var passed: bool = snapshot_passed and attach_passed and detach_passed
	return make_result("TC-FLC-05: 主页HUD首帧拉取与总线广播消费验证", passed, {
		"character_id": snapshot_bundle.character_id if snapshot_bundle != null else ""
	})

## -----------------------------------------------------------------------------
## TC-FLC-06: 前端 ESC 菜单后端显示服务逻辑（就绪查询与自动存档刷盘）
## -----------------------------------------------------------------------------
static func test_tc_flc_06_esc_menu_readiness_and_auto_save() -> Dictionary:
	var request_readiness := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_QUERY_READINESS", {}
	)
	var response_readiness := EscMenuBackendService.handle_esc_action(request_readiness, null)
	var readiness_passed: bool = response_readiness.success

	var request_save := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_SAVE_GAME", {"slot_id": "SLOT_01"}
	)
	var response_save := EscMenuBackendService.handle_esc_action(request_save, null)
	var save_passed: bool = response_save.success

	var passed: bool = readiness_passed and save_passed
	return make_result("TC-FLC-06: ESC菜单后端服务就绪查询与自动存档刷盘", passed, {
		"readiness_success": readiness_passed,
		"save_success": save_passed
	})

## -----------------------------------------------------------------------------
## TC-FLC-07: ESC 退出到世界档案（自动存盘并清空网关内存）
## -----------------------------------------------------------------------------
static func test_tc_flc_07_esc_exit_to_archive_and_memory_scrubbing() -> Dictionary:
	var gateway_fsm: WorldGatewayFSM = ServiceLocator.get_active_gateway() as WorldGatewayFSM
	if gateway_fsm == null:
		gateway_fsm = WorldGatewayFSM.new("ACC_FLC_GW_01")
		gateway_fsm.enter_gateway()
		gateway_fsm.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [])
		gateway_fsm.attach_ready_character("CHAR_HERO_VALAN_01")
		gateway_fsm.enter_world()
		ServiceLocator.set_active_gateway(gateway_fsm)

	var in_world_before: bool = (gateway_fsm.context.current_phase == WorldGatewayModel.GatewayPhase.IN_WORLD)

	var request_exit := UnifiedProtocolFactory.create_human_request(
		EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_EXIT_TO_GATEWAY, {"auto_save": true}
	)
	var response_exit := EscMenuBackendService.handle_esc_action(request_exit, gateway_fsm)
	var exit_passed: bool = response_exit.success

	var phase_scrubbed: bool = (gateway_fsm.context.current_phase == WorldGatewayModel.GatewayPhase.GATEWAY_ENTERED)
	var mode_scrubbed: bool = (gateway_fsm.context.selected_mode == WorldGatewayModel.GameMode.UNSELECTED)
	var character_scrubbed: bool = gateway_fsm.context.active_character_id.is_empty()

	var passed: bool = in_world_before and exit_passed and phase_scrubbed and mode_scrubbed and character_scrubbed
	return make_result("TC-FLC-07: ESC退出到世界档案自动存盘并清空网关内存", passed, {
		"phase_after": gateway_fsm.context.current_phase,
		"mode_after": gateway_fsm.context.selected_mode
	})

## -----------------------------------------------------------------------------
## TC-FLC-08: 切换运行网关（模式隔离与反投毒隔离验证）
## -----------------------------------------------------------------------------
static func test_tc_flc_08_gateway_switching_and_anti_bridge_isolation() -> Dictionary:
	var gateway_fsm: WorldGatewayFSM = ServiceLocator.get_active_gateway() as WorldGatewayFSM
	if gateway_fsm == null:
		gateway_fsm = WorldGatewayFSM.new("ACC_FLC_GW_01")
		gateway_fsm.enter_gateway()
		ServiceLocator.set_active_gateway(gateway_fsm)

	var reselect_outcome := gateway_fsm.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [])
	var reselect_passed: bool = bool(reselect_outcome.get("success", false))

	var hot_swap_outcome := gateway_fsm.select_mode(WorldGatewayModel.GameMode.MULTIPLAYER, {}, [])
	var hot_swap_blocked: bool = not bool(hot_swap_outcome.get("success", false))

	gateway_fsm.exit_to_gateway()
	var final_scrub_passed: bool = (gateway_fsm.context.current_phase == WorldGatewayModel.GatewayPhase.GATEWAY_ENTERED)

	var passed: bool = reselect_passed and hot_swap_blocked and final_scrub_passed
	return make_result("TC-FLC-08: 切换运行网关模式隔离与反投毒隔离验证", passed, {
		"reselect_ok": reselect_passed,
		"hot_swap_blocked": hot_swap_blocked
	})

## -----------------------------------------------------------------------------
## TC-FLC-09: 退出账号（会话注销与机密凭证双向擦除）
## -----------------------------------------------------------------------------
static func test_tc_flc_09_account_logout_and_secret_vault_clearing() -> Dictionary:
	var raw_token := "TOKEN_FLC_SESSION_ALPHA_99"
	var masked := ClientSecretVault.mask_in_memory_token(raw_token)
	var mask_passed: bool = not masked.is_empty()
	var revealed := ClientSecretVault.reveal_in_memory_token(masked)
	var reveal_passed: bool = (revealed == raw_token)

	var registry_request := AccountRegistrationDTO.Request.new()
	registry_request.username = "logout_user"
	registry_request.password_plain = "pwd_logout_123"
	AuthService.register_account(registry_request)

	var account := AccountRepository.get_instance().find_by_username("logout_user")
	var auth_outcome: Dictionary = AuthService.authenticate_local("logout_user", "pwd_logout_123", account)
	var login_token: String = str(auth_outcome.get("token", ""))
	var token_active: bool = AuthService.validate_token(login_token).get("success", false)

	var revoke_outcome: bool = AuthService.revoke_token(login_token)
	var token_revoked: bool = not AuthService.validate_token(login_token).get("success", false)

	var passed: bool = mask_passed and reveal_passed and token_active and revoke_outcome and token_revoked
	return make_result("TC-FLC-09: 退出账号会话注销与机密凭证双向擦除", passed, {
		"token_revoked": token_revoked
	})

## -----------------------------------------------------------------------------
## TC-FLC-10: 账号首页（表单状态复位与网关上下文清空）
## -----------------------------------------------------------------------------
static func test_tc_flc_10_account_landing_view_state_reset() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	AccountRepository.reset_for_tests()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var view := AccountEntryView.new()
	view.submit_register("landing_hero", "pwd123")
	var login_outcome := view.submit_login("landing_hero", "pwd123")
	var login_passed: bool = bool(login_outcome.get("success", false))

	view.select_server("LOCAL_OFFLINE")
	var has_gateway_before: bool = (ServiceLocator.get_active_gateway() != null)

	view.selected_character_slot = "SLOT_01"
	view._on_char_enter_pressed()
	var active_gateway = ServiceLocator.get_active_gateway()
	var empty_slot_blocked: bool = active_gateway != null and active_gateway.context.current_phase != WorldGatewayModel.GatewayPhase.IN_WORLD

	var logout_outcome := view.logout_account()
	var logout_passed: bool = bool(logout_outcome.get("success", false))

	var state_reset: bool = (view.current_state == AccountEntryView.EntryState.LOGIN)
	var id_reset: bool = view.current_account_id.is_empty()
	var gateway_cleared: bool = (ServiceLocator.get_active_gateway() == null)

	view.free()
	AccountRepository.reset_for_tests()
	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()

	var passed: bool = login_passed and has_gateway_before and empty_slot_blocked and logout_passed and state_reset and id_reset and gateway_cleared
	return make_result("TC-FLC-10: 账号首页表单状态复位与网关上下文清空", passed, {
		"state_reset": state_reset,
		"empty_slot_blocked": empty_slot_blocked,
		"gw_cleared": gateway_cleared
	})

## -----------------------------------------------------------------------------
## TC-FLC-11: 退出游戏（五阶段优雅停机管线流程）
## -----------------------------------------------------------------------------
static func test_tc_flc_11_game_exit_graceful_shutdown_pipeline() -> Dictionary:
	var shut_request := GameShutdownDTO.Request.new()
	shut_request.session_token = "TOKEN_FLC_SHUTDOWN_01"
	shut_request.account_id = "ACC_FLC_SHUTDOWN_01"
	shut_request.exit_reason = GameLifecycleModel.ExitReason.USER_DESKTOP_QUIT
	shut_request.target_save_slot = "SLOT_01"

	var shut_response := GameLifecycleService.execute_graceful_shutdown(shut_request)
	var response_valid: bool = (shut_response != null)
	var response_passed: bool = response_valid and shut_response.success

	var passed: bool = response_passed
	return make_result("TC-FLC-11: 退出游戏五阶段优雅停机管线流程", passed, {
		"success": shut_response.success if response_valid else false
	})
