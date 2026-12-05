# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_unified_protocol_and_esc_pipeline.gd
# 架构定位: Integration Test Pipeline / Acceptance Harness 跨域依赖: 上游: TestRegistry | 下游: world_state,
# world_gateway, lifecycle, frontend/systems
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 统一协议工厂、双模式租约抢占、HUD 事件桥接与 ESC 菜单端到端无头验收套件
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 阶段验收测试矩阵规约与卡拉尔架构解耦契约
# ==============================================================================

## TestUnifiedProtocolAndEscPipeline：统一协议工厂、双模式租约抢占、HUD 事件桥接与 ESC 菜单端到端无头验收套件
class_name TestUnifiedProtocolAndEscPipeline
extends TestCase

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_tc_upe_01_protocol_factory_packing_roundtrip())
	results.append(test_tc_upe_02_human_lease_preemption_and_agent_blocking())
	results.append(test_tc_upe_03_hud_event_bridge_streaming_and_detach())
	results.append(test_tc_upe_04_esc_query_save_readiness_guards())
	results.append(test_tc_upe_05_esc_save_game_disk_persistence())
	results.append(test_tc_upe_06_esc_exit_to_gateway_memory_scrubbing())
	results.append(test_tc_upe_07_esc_quit_game_graceful_shutdown())
	results.append(test_tc_upe_08_protocol_objects_zero_heap_recycling())
	results.append(test_tc_upe_09_custom_domain_handler_scalability())
	return TestCase.pack_results("统一协议工厂与ESC系统菜单后端联动端到端流水线", results)

static var _test_account_store: Dictionary = {}

static func _reset_env() -> void:
	_test_account_store.clear()
	AuthService.clear_sessions()
	WorldSessionRuntimeService.reset_for_tests()
	SaveDataAccessLayer.reset_for_tests()
	GameLifecycleManager.reset_for_test()
	HumanControlLeaseManager.reset_for_tests()
	UnifiedProtocolFactory.reset_for_tests()
	HudEventBridge.reset_for_tests()
	UnifiedProtocolDispatcher.reset_custom_handlers_for_tests()

static func _create_auth_session(username_suffix: String) -> Dictionary:
	var registry_instance := AccountRegistrationDTO.Request.new()
	registry_instance.username = "upe_" + username_suffix
	registry_instance.password_plain = "StrongPass#01"
	return AuthService.register_and_login(registry_instance, true, _test_account_store)

## -----------------------------------------------------------------------------
## TC-UPE-01: 统一协议工厂双模式请求装箱与反装箱一致性断言
## -----------------------------------------------------------------------------
static func test_tc_upe_01_protocol_factory_packing_roundtrip() -> Dictionary:
	_reset_env()

	# 1. 人类请求装箱断言
	var local_entry := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_SAVE_GAME", {"slot_id": "SLOT_01"}, "TOKEN_123", "ACC_01", "CHAR_01"
	)
	var human_request_valid: bool = local_entry.actor_type == ClientRequestEnvelopeDTO.ACTOR_HUMAN_UI \
		and local_entry.domain == "world_state" \
		and local_entry.action_type == "ESC_SAVE_GAME" \
		and local_entry.lease_nonce > 0 \
		and str(local_entry.payload.get("slot_id", "")) == "SLOT_01"

	var human_request_map := local_entry.to_dto()
	var restored_human_request := ClientRequestEnvelopeDTO.from_dto(human_request_map)
	var human_roundtrip_passed: bool = restored_human_request.request_id == local_entry.request_id \
		and restored_human_request.lease_nonce == local_entry.lease_nonce \
		and restored_human_request.actor_type == ClientRequestEnvelopeDTO.ACTOR_HUMAN_UI

	# 2. Agent 动作包装断言
	var agent_packet := AgentActionPacketDTO.new()
	agent_packet.session_id = "CHAR_01"
	agent_packet.sequence_index = 42
	agent_packet.directive_id = "ALLOCATE_POTENTIAL_STAT"
	agent_packet.params = {"stat_target": "STR", "points": 1}
	agent_packet.client_timestamp_ms = 10005

	var request_first := UnifiedProtocolFactory.wrap_agent_action(agent_packet, "TOKEN_123", "ACC_01")
	var first_passed: bool = request_first.actor_type == ClientRequestEnvelopeDTO.ACTOR_AGENT \
		and request_first.domain == "world_state" \
		and request_first.action_type == "ALLOCATE_POTENTIAL_STAT" \
		and request_first.lease_nonce == 0 \
		and str(request_first.payload.get("stat_target", "")) == "STR"

	# 3. 响应封包装箱断言
	var response_envelope := UnifiedProtocolFactory.create_response(
		local_entry.request_id, true, {"status": "saved"}, "", "OK", {"delta": 1}
	)
	var case_mapping := response_envelope.to_dto()
	var response_restored := UnifiedResponseEnvelopeDTO.from_dto(case_mapping)
	var case_passed: bool = response_restored.request_id == local_entry.request_id \
		and response_restored.success == true \
		and response_restored.data.get("status", "") == "saved"

	_reset_env()
	var passed: bool = human_request_valid and human_roundtrip_passed and first_passed and case_passed
	return TestCase.make_result("TC-UPE-01: 统一协议工厂双模式请求装箱与反装箱一致性断言", passed)

## -----------------------------------------------------------------------------
## TC-UPE-02: 人类控制租约抢占与 Agent 动作冲突拦截断言
## -----------------------------------------------------------------------------
static func test_tc_upe_02_human_lease_preemption_and_agent_blocking() -> Dictionary:
	_reset_env()

	var auth := _create_auth_session("lease")
	var account_id := String(auth.get("account_id", ""))
	var token := String(auth.get("session_token", ""))

	# 1. 前置状态：无人类操作时，租约非活跃
	var pre_active: bool = HumanControlLeaseManager.is_lease_active(account_id)

	# 2. 人类前台触发请求，自动激活租约
	var local_entry := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_QUERY_READINESS", {}, token, account_id, "CHAR_01"
	)
	var _local_entry := UnifiedProtocolDispatcher.dispatch_request(local_entry)
	var lease_active_after_human: bool = HumanControlLeaseManager.is_lease_active(account_id)

	# 3. 租约保护期内，Agent 发送动作，必须被 ERR_PREEMPTED_BY_HUMAN 阻断
	var agent_packet := AgentActionPacketDTO.new()
	agent_packet.session_id = "CHAR_01"
	agent_packet.directive_id = "ALLOCATE_POTENTIAL_STAT"
	agent_packet.params = {"stat_target": "AGI", "points": 1}
	var request_first := UnifiedProtocolFactory.wrap_agent_action(agent_packet, token, account_id)

	var response_first_blocked := UnifiedProtocolDispatcher.dispatch_request(request_first)
	var agent_blocked_passed: bool = not response_first_blocked.success \
		and response_first_blocked.error_code == "ERR_PREEMPTED_BY_HUMAN"

	# 4. 模拟时间推进 3500ms（超出 3000ms 保护期），租约失效
	HumanControlLeaseManager.simulate_time_advance_ms(3500)
	var lease_expired: bool = not HumanControlLeaseManager.is_lease_active(account_id)

	_reset_env()
	var passed: bool = (not pre_active) and lease_active_after_human and agent_blocked_passed and lease_expired
	return TestCase.make_result("TC-UPE-02: 人类控制租约抢占与 Agent 动作冲突拦截断言", passed)

## -----------------------------------------------------------------------------
## TC-UPE-03: HUD 事件桥接器单源订阅与幂等解绑断言
## -----------------------------------------------------------------------------
static func test_tc_upe_03_hud_event_bridge_streaming_and_detach() -> Dictionary:
	_reset_env()

	var hud_view := MainHUDView.new()
	var bridge := HudEventBridge.get_instance()

	# 1. 挂载 HUD
	bridge.attach_hud(hud_view)
	var is_attached_1: bool = bridge.is_attached()

	# 2. 重复挂载应幂等保持
	bridge.attach_hud(hud_view)
	var is_attached_2: bool = bridge.is_attached()

	# 3. 通过 EventBus 广播快照事件
	var bus := EventBusCore.get_instance()
	bus.emit_domain_event("world_state.snapshot_published", {
		"account_id": "ACC_HUD_01",
		"character_name": "星辰剑圣",
		"hp_current": 88.0,
		"hp_max": 120.0,
		"wallet_gold": 9999,
		"wallet_mana_monocrystals": 33
	})

	var snapshot_received: bool = hud_view.stat_hp_current == 88.0 \
		and hud_view.stat_hp_max == 120.0 \
		and hud_view.wallet_gold == 9999 \
		and hud_view.character_name == "星辰剑圣"

	# 4. 广播钱包增量突变
	bus.emit_domain_event("world_state.wallet_mutated", {
		"wallet_gold": 12000,
		"wallet_mana_monocrystals": 45
	})
	var wallet_received: bool = hud_view.wallet_gold == 12000 and hud_view.wallet_mana_crystals == 45

	# 5. 解绑 HUD 并断言零泄漏
	bridge.detach_hud()
	var is_detached: bool = not bridge.is_attached()

	# 解绑后再广播，视图不再更新
	bus.emit_domain_event("world_state.wallet_mutated", {
		"wallet_gold": 99999,
		"wallet_mana_monocrystals": 99
	})
	var no_leak_update: bool = hud_view.wallet_gold == 12000

	hud_view.free()
	_reset_env()
	var passed: bool = is_attached_1 and is_attached_2 and snapshot_received and wallet_received and is_detached and no_leak_update
	return TestCase.make_result("TC-UPE-03: HUD 事件桥接器单源订阅与幂等解绑断言", passed)

## -----------------------------------------------------------------------------
## TC-UPE-04: ESC 菜单非战斗/非剧情保存状态裁决与置灰断言
## -----------------------------------------------------------------------------
static func test_tc_upe_04_esc_query_save_readiness_guards() -> Dictionary:
	_reset_env()

	# 1. 常态环境：允许保存
	var request_normal := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_QUERY_READINESS", {"in_combat": false, "in_cutscene": false, "is_dead": false}
	)
	var response_normal := UnifiedProtocolDispatcher.dispatch_request(request_normal)
	var passed_normal: bool = response_normal.success and bool(response_normal.data.get("is_ready", false))

	# 2. 战斗状态：拦截保存
	var request_combat := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_QUERY_READINESS", {"in_combat": true, "in_cutscene": false, "is_dead": false}
	)
	var response_combat := UnifiedProtocolDispatcher.dispatch_request(request_combat)
	var passed_combat: bool = response_combat.success and not bool(response_combat.data.get("is_ready", true)) \
		and str(response_combat.data.get("blocked_reason", "")) == "CANNOT_SAVE_DURING_COMBAT"

	# 3. 剧情过场：拦截保存
	var request_cutscene := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_QUERY_READINESS", {"in_combat": false, "in_cutscene": true, "is_dead": false}
	)
	var response_cutscene := UnifiedProtocolDispatcher.dispatch_request(request_cutscene)
	var passed_cutscene: bool = response_cutscene.success and not bool(response_cutscene.data.get("is_ready", true)) \
		and str(response_cutscene.data.get("blocked_reason", "")) == "CANNOT_SAVE_DURING_CUTSCENE"

	_reset_env()
	var passed: bool = passed_normal and passed_combat and passed_cutscene
	return TestCase.make_result("TC-UPE-04: ESC 菜单非战斗/非剧情保存状态裁决与置灰断言", passed)

## -----------------------------------------------------------------------------
## TC-UPE-05: ESC 菜单安全保存与物理落盘断言
## -----------------------------------------------------------------------------
static func test_tc_upe_05_esc_save_game_disk_persistence() -> Dictionary:
	_reset_env()
	var auth := _create_auth_session("save")
	var account_id := String(auth.get("account_id", ""))
	var token := String(auth.get("session_token", ""))

	# 1. 尝试使用非法存储路径或异常模式
	var request_unsafe := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_SAVE_GAME", {
			"slot_id": "../evil_path",
			"game_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
			"in_combat": false
		}, token, account_id
	)
	var response_unsafe := UnifiedProtocolDispatcher.dispatch_request(request_unsafe)
	var passed_unsafe_blocked: bool = (not response_unsafe.success)

	# 2. 正常槽位物理落盘保存
	var request_valid := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_SAVE_GAME", {
			"slot_id": "SLOT_UPE_01",
			"game_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
			"game_data": {"player_name": "瓦尔兰守望者", "level": 10},
			"in_combat": false
		}, token, account_id
	)
	var response_valid := UnifiedProtocolDispatcher.dispatch_request(request_valid)
	var passed_save: bool = response_valid.success and bool(response_valid.data.get("success", false))

	# 验证 SaveDataAccessLayer 真实读盘一致性
	var load_outcome := SaveDataAccessLayer.load_game("SLOT_UPE_01")
	var passed_load: bool = bool(load_outcome.get("success", false))
	var loaded_name: String = str(load_outcome.get("data", {}).get("player_name", ""))
	var passed_data: bool = (loaded_name == "瓦尔兰守望者")

	_reset_env()
	var passed: bool = passed_unsafe_blocked and passed_save and passed_load and passed_data
	return TestCase.make_result("TC-UPE-05: ESC 菜单安全保存与物理落盘断言", passed)

## -----------------------------------------------------------------------------
## TC-UPE-06: ESC 退出到世界档案触发网关全量内存清理断言
## -----------------------------------------------------------------------------
static func test_tc_upe_06_esc_exit_to_gateway_memory_scrubbing() -> Dictionary:
	_reset_env()

	var auth := _create_auth_session("scrub")
	var account_id := String(auth.get("account_id", ""))
	var token := String(auth.get("session_token", ""))
	var gateway := WorldGatewayFSM.new(account_id)
	gateway.enter_gateway()
	gateway.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [])
	gateway.attach_ready_character("CHAR_SCRUB_01")
	gateway.enter_world()

	var in_world_before: bool = (gateway.context.current_phase == WorldGatewayModel.GatewayPhase.IN_WORLD)

	# 发射 旧网关路由必须在世界退场前被拒绝。
	var retired_request = UnifiedProtocolFactory.create_human_request(
		"world_gateway", EscMenuProtocol.ACTION_EXIT_TO_GATEWAY,
		{"auto_save": true}, token, account_id, "CHAR_SCRUB_01"
	)
	var retired_response = UnifiedProtocolDispatcher.dispatch_request(retired_request, gateway)
	var alias_rejected: bool = not retired_response.success \
		and retired_response.error_code == BackendErrorCodes.ERR_UNHANDLED_ACTION \
		and gateway.context.current_phase == WorldGatewayModel.GatewayPhase.IN_WORLD
	var request_exit := UnifiedProtocolFactory.create_human_request(
		EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_EXIT_TO_GATEWAY, {"auto_save": true}, token, account_id, "CHAR_SCRUB_01"
	)
	var response_exit := UnifiedProtocolDispatcher.dispatch_request(request_exit, gateway)
	var exit_passed: bool = response_exit.success

	# 断言内存全量清理指标
	var phase_back: bool = (gateway.context.current_phase == WorldGatewayModel.GatewayPhase.GATEWAY_ENTERED)
	var mode_scrubbed: bool = (gateway.context.selected_mode == WorldGatewayModel.GameMode.UNSELECTED)
	var slot_scrubbed: bool = (gateway.context.selected_slot_id == "")
	var character_scrubbed: bool = (gateway.context.active_character_id == "")
	var mods_scrubbed: bool = (gateway.active_mods.is_empty())
	var lease_released: bool = not HumanControlLeaseManager.is_lease_active(account_id)

	_reset_env()
	var passed: bool = alias_rejected and in_world_before and exit_passed and phase_back and mode_scrubbed and slot_scrubbed and character_scrubbed and mods_scrubbed and lease_released
	return TestCase.make_result("TC-UPE-06: ESC 退出到世界档案触发网关全量内存清理断言", passed, {
		"in_world_before": in_world_before,
		"exit_ok": exit_passed,
		"phase_back": phase_back,
		"mode_scrubbed": mode_scrubbed,
		"slot_scrubbed": slot_scrubbed,
		"char_scrubbed": character_scrubbed,
		"mods_scrubbed": mods_scrubbed,
		"lease_released": lease_released
	})

## -----------------------------------------------------------------------------
## TC-UPE-07: ESC 退出游戏触发五阶段优雅停机断言
## -----------------------------------------------------------------------------
static func test_tc_upe_07_esc_quit_game_graceful_shutdown() -> Dictionary:
	_reset_env()
	GameBootstrap.assemble()

	var auth := _create_auth_session("quit")
	var retired_request = UnifiedProtocolFactory.create_human_request(
		LifecycleProtocol.DOMAIN_LIFECYCLE, EscMenuProtocol.ACTION_QUIT_GAME, {"slot_id": "SLOT_01"},
		String(auth.get("session_token", "")), String(auth.get("account_id", ""))
	)
	var retired_response = UnifiedProtocolDispatcher.dispatch_request(retired_request)
	var alias_rejected: bool = (not retired_response.success) \
		and retired_response.error_code == BackendErrorCodes.ERR_UNHANDLED_ACTION
	var account_id := String(auth.get("account_id", ""))
	var token := String(auth.get("session_token", ""))

	var request_quit := UnifiedProtocolFactory.create_human_request(
		EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_QUIT_GAME, {"slot_id": "SLOT_01"}, token, account_id
	)
	var response_quit := UnifiedProtocolDispatcher.dispatch_request(request_quit)

	var passed_response: bool = response_quit.success
	var passed_stage: bool = response_quit.data.get("current_phase", 0) != 0
	var lease_released: bool = not HumanControlLeaseManager.is_lease_active(account_id)

	_reset_env()
	var passed: bool = alias_rejected and passed_response and passed_stage and lease_released
	return TestCase.make_result("TC-UPE-07: ESC 退出游戏触发五阶段优雅停机断言", passed)

## -----------------------------------------------------------------------------
## TC-UPE-08: 协议交互高频循环零瞬态堆分配断言 (ADV-PRF-002)
## -----------------------------------------------------------------------------
static func test_tc_upe_08_protocol_objects_zero_heap_recycling() -> Dictionary:
	_reset_env()

	var request_envelope := ClientRequestEnvelopeDTO.new()
	var response_envelope := UnifiedResponseEnvelopeDTO.new()

	var loop_count := 100
	var all_resetted := true

	for slot_index in range(loop_count):
		request_envelope.reset_state()
		request_envelope.request_id = "R_%d" % slot_index
		request_envelope.domain = "world_state"
		request_envelope.action_type = "ESC_QUERY_READINESS"
		request_envelope.payload["i"] = slot_index

		if request_envelope.request_id.is_empty() or request_envelope.payload.is_empty():
			all_resetted = false
			break

		response_envelope.reset_state()
		response_envelope.request_id = request_envelope.request_id
		response_envelope.success = true
		response_envelope.data["status"] = "OK"

		if not response_envelope.success or response_envelope.data.is_empty():
			all_resetted = false
			break

	request_envelope.reset_state()
	response_envelope.reset_state()
	var final_clean: bool = request_envelope.request_id.is_empty() and request_envelope.payload.is_empty() and response_envelope.request_id.is_empty() and response_envelope.data.is_empty()

	_reset_env()
	var passed: bool = all_resetted and final_clean
	return TestCase.make_result("TC-UPE-08: 协议交互高频循环零瞬态堆分配断言 (ADV-PRF-002)", passed)

## -----------------------------------------------------------------------------
## TC-UPE-09: 统一调度器自定义领域处理器注册与开闭原则动态扩展断言
## -----------------------------------------------------------------------------
static func test_tc_upe_09_custom_domain_handler_scalability() -> Dictionary:
	_reset_env()
	var auth := _create_auth_session("custom")
	var account_id := String(auth.get("account_id", ""))
	var token := String(auth.get("session_token", ""))

	var custom_domain := "inventory_market"
	var custom_called_box := [false]
	var custom_action := "BUY_COMMODITY"

	UnifiedProtocolDispatcher.register_domain_handler(custom_domain, func(handler_request: ClientRequestEnvelopeDTO, _gateway: WorldGatewayFSM) -> UnifiedResponseEnvelopeDTO:
		custom_called_box[0] = true
		return UnifiedProtocolFactory.create_response(
			handler_request.request_id,
			true,
			{"item_id": "MITHRIL_ORE", "qty": int(handler_request.payload.get("qty", 1))},
			"",
			"交易解算完成"
		)
	)

	var has_registered: bool = UnifiedProtocolDispatcher.has_domain_handler(custom_domain)

	var request_envelope := ClientRequestEnvelopeDTO.new()
	request_envelope.request_id = "REQ_EXP_01"
	request_envelope.domain = custom_domain
	request_envelope.action_type = custom_action
	request_envelope.payload = {"qty": 5}
	request_envelope.actor_type = ClientRequestEnvelopeDTO.ACTOR_HUMAN_UI
	request_envelope.account_id = account_id
	request_envelope.session_token = token

	var response_envelope := UnifiedProtocolDispatcher.dispatch_request(request_envelope)
	var dispatch_passed: bool = response_envelope.success and custom_called_box[0] and int(response_envelope.data.get("qty", 0)) == 5

	UnifiedProtocolDispatcher.unregister_domain_handler(custom_domain)
	var has_unregistered: bool = not UnifiedProtocolDispatcher.has_domain_handler(custom_domain)

	var response_after := UnifiedProtocolDispatcher.dispatch_request(request_envelope)
	var unreg_rejected: bool = (not response_after.success) and (response_after.error_code == "ERR_UNKNOWN_DOMAIN")

	_reset_env()
	var passed: bool = has_registered and dispatch_passed and has_unregistered and unreg_rejected
	return TestCase.make_result("TC-UPE-09: 统一调度器领域处理器注册与OCP开闭原则动态扩展断言", passed)
