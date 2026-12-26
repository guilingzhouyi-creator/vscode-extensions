# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_full_chain_backend_protocol_and_lifecycle_pipeline.gd
# 架构定位: Integration Test Pipeline / Full-Chain Acceptance Harness
# 依赖与触发: 上游: TestRegistry | 下游: account, world_gateway, character_creation,
#           world_state, lifecycle, persistence_protocol
# 职责说明: 全 11 环前后端交互协议数据流与后端流转无头集成验收流水线，
#           涵盖端到端正向流转、EventBus双载荷与分流、序章交接精度、HUD常驻与节流、
#           ESC防残缺覆盖、活跃世界禁切网关、令牌脱敏注销、诚实停机失败及对称解体守恒。
# 退出语义与设计依据: 全流程数据流交互契约规约 (TC-CHAIN-01 ~ TC-CHAIN-10, ADV-PRF-002)
# ==============================================================================

## TestFullChainBackendProtocolAndLifecyclePipeline：全 11 环前后端交互协议数据流与后端流转无头集成验收流水线，
class_name TestFullChainBackendProtocolAndLifecyclePipeline
extends TestCase

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_chain_01_full_eleven_link_backend_protocol_e2e())
	results.append(test_chain_02_event_packet_dual_payload_and_channel_isolation())
	results.append(test_chain_03_prologue_handoff_l3_attrs_and_location_continuity())
	results.append(test_chain_04_resident_hud_dirty_throttling_and_source_parity())
	results.append(test_chain_05_esc_exit_blocks_three_field_stub_overwrite())
	results.append(test_chain_06_active_world_blocks_hot_swap_and_exit_refreshes_probe())
	results.append(test_chain_07_session_token_vault_masking_and_logout_revocation())
	results.append(test_chain_08_honest_shutdown_failure_vs_force_quit_degradation())
	results.append(test_chain_09_double_cycle_bootstrap_teardown_symmetry())
	results.append(test_chain_10_protocol_pool_and_deterministic_high_freq_conservation())
	results.append(test_chain_11_bridge_pool_and_auth_parity())
	results.append(test_chain_12_backend_esc_pause_guard_logout_isolation_and_shutdown_cleanup())
	_teardown_env()
	return TestCase.pack_results("全流程前后端交互协议与后端联调验收流水线", results)

static func _setup_env() -> void:
	TestFullChainBackendHelper.setup_env()

static func _teardown_env() -> void:
	TestFullChainBackendHelper.teardown_env()

## 重建账号仓储和运行时后，通过公共协议重选档位并读取已提交序章进度。
static func _reload_e2e_prologue(account_identifier: String, character_identifier: String, login_credentials: Dictionary) -> Dictionary:
	WorldSessionRuntimeService.reset_for_tests()
	AuthService.clear_sessions()
	var repository := AccountRepository.get_instance()
	repository.load_all()
	var login := _dispatch("account", "LOGIN_LOCAL", login_credentials)
	var token := String(login.data.get("session_token", ""))
	_dispatch("world_gateway", "ENTER_GATEWAY", {}, token, account_identifier)
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_E2E",
		"slot_id": "SLOT_99"
	}, token, account_identifier)
	var restored := _dispatch("prologue", "GET_PROLOGUE_STATE", {}, token, account_identifier, character_identifier)
	return {"token": token, "step_index": restored.data.get("step_index", -1)}

static func _dispatch(domain: String, action_type: String, payload: Dictionary = {}, token: String = "", account_id: String = "", character_id: String = "") -> UnifiedResponseEnvelopeDTO:
	return TestFullChainBackendHelper.dispatch(domain, action_type, payload, token, account_id, character_id)

## TC-CHAIN-01: 全 11 环纯协议端到端流转（无需前端视图即可独立跑通）
static func test_chain_01_full_eleven_link_backend_protocol_e2e() -> Dictionary:
	_setup_env()

	# 1. 注册并自动登录
	var login_credentials := {
		"username": "chain_hero_e2e",
		"password_plain": "SecretPass999",
		"device_fingerprint": "FP_CHAIN_01",
		"auto_login": true
	}
	var case_registry := _dispatch("account", "REGISTER_ACCOUNT", login_credentials)
	var account_identifier := String(case_registry.data.get("account_id", ""))
	var token := String(case_registry.data.get("session_token", ""))
	var passed_n1: bool = case_registry.success and not account_identifier.is_empty() and not token.is_empty()

	# 2. 进入网关并选择单机世界档案
	var case_gateway := _dispatch("world_gateway", "ENTER_GATEWAY", {}, token, account_identifier)
	var case_selection := _dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_E2E",
		"world_name": "Kalar_Chain_World",
		"slot_id": "SLOT_99",
		"create_if_missing": true
	}, token, account_identifier)
	var passed_n2: bool = case_gateway.success and not (case_gateway.data.get("probe_reports", {}) as Dictionary).is_empty() and case_selection.success

	# 3. 权威创角（自动派生属性与开局事件流，启动序章）
	var case_character := _dispatch("character_creation", "CREATE_AUTHORITATIVE_CHARACTER", {
		"world_id": "WORLD_CHAIN_E2E",
		"slot_id": "SLOT_99",
		"slot_index": 99,
		"character_name": "ValenChain",
		"request_seed": 778899
	}, token, account_identifier)
	var character_identifier := String(case_character.data.get("character_id", ""))
	var passed_n3: bool = case_character.success and not character_identifier.is_empty() and bool(case_character.data.get("prologue_started", false))

	# 4. 序章推进 + 无头 CG 触发与完结交接至探索态
	var advance_payload := {"choice_id": "NEXT", "expected_revision": 0, "operation_id": "e2e-prologue-advance"}
	var case_adv := _dispatch("prologue", "ADVANCE_PROLOGUE", advance_payload, token, account_identifier, character_identifier)
	var stale_step := _dispatch("prologue", "ADVANCE_PROLOGUE", {"choice_id": "NEXT", "expected_revision": 0}, token, account_identifier, character_identifier)
	var reload_result := _reload_e2e_prologue(account_identifier, character_identifier, login_credentials)
	token = String(reload_result.get("token", ""))
	var recovered_step := int(reload_result.get("step_index", -1))
	var replay := _dispatch("prologue", "ADVANCE_PROLOGUE", advance_payload, token, account_identifier, character_identifier)
	var conflict_payload := advance_payload.duplicate()
	conflict_payload["choice_id"] = "DIFFERENT"
	var conflict := _dispatch("prologue", "ADVANCE_PROLOGUE", conflict_payload, token, account_identifier, character_identifier)
	var after_replay := _dispatch("prologue", "GET_PROLOGUE_STATE", {}, token, account_identifier, character_identifier)
	var passed_replay := replay.success and JSON.stringify(replay.data) == JSON.stringify(case_adv.data) \
		and int(after_replay.data.get("step_index", -1)) == recovered_step \
		and not conflict.success and conflict.error_code == BackendDomainErrorCodes.ERR_PROLOGUE_OPERATION_CONFLICT
	var case_done := _dispatch("prologue", "COMPLETE_PROLOGUE", {"cutscene_id": "cs_prologue_awakening"}, token, account_identifier, character_identifier)
	var init_snapshot: Dictionary = case_done.data.get("initial_hud_snapshot", {})
	var receipt := PrologueCutscenePort.get_last_receipt()
	var passed_n4: bool = case_adv.success and not stale_step.success and stale_step.error_code == BackendDomainErrorCodes.ERR_STEP_MISMATCH \
		and passed_replay and recovered_step > 0 and recovered_step == int(case_adv.data.get("step_index", -2)) \
		and case_done.success and bool(case_done.data.get("completed", false)) \
		and String(init_snapshot.get("character_id", "")) == character_identifier \
		and bool(receipt.get("executed", false)) and String(receipt.get("cutscene_id", "")) == "cs_prologue_awakening"

	# 5. 主页 HUD 常驻拉取 + 世界时钟推进同步
	var case_hud := _dispatch("world_state", "PULL_HUD_SNAPSHOT", {}, token, account_identifier, character_identifier)
	var case_tick := _dispatch("world_state", "TICK_WORLD_CLOCK", {"clock_hours_delta": 6, "wallet_gold_delta": 120}, token, account_identifier, character_identifier)
	WorldSessionRuntimeService.advance_from_simulation(6, Time.get_ticks_msec() + 1000)
	var after_simulation := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	var pulled_snapshot: Dictionary = case_hud.data.get("hud_snapshot", {})
	var ticked_snapshot: Dictionary = case_tick.data.get("hud_snapshot", {})
	var passed_n5: bool = case_hud.success and bool(case_hud.data.get("world_active", false)) \
		and String(pulled_snapshot.get("character_id", "")) == character_identifier \
		and int(ticked_snapshot.get("wallet_gold", -1)) == int(pulled_snapshot.get("wallet_gold", 0)) \
		and after_simulation.world_generation == int(pulled_snapshot.get("world_generation", 0)) \
		and after_simulation.world_revision > int(pulled_snapshot.get("world_revision", 0))

	# 6 & 7. ESC 菜单状态 + 安全存档 + 退出世界返回网关
	var case_esc_state := _dispatch("world_state", "ESC_GET_MENU_STATE", {}, token, account_identifier, character_identifier)
	var case_esc_save := _dispatch("world_state", "ESC_SAVE_GAME", {"slot_id": "SLOT_99"}, token, account_identifier, character_identifier)
	var case_exit_world := _dispatch("world_state", "ESC_EXIT_TO_GATEWAY", {"slot_id": "SLOT_99", "auto_save": true}, token, account_identifier, character_identifier)
	var passed_n6_n7: bool = case_esc_state.success and bool(case_esc_state.data.get("can_save", false)) \
		and case_esc_save.success and case_exit_world.success and not WorldSessionRuntimeService.has_active_world()

	# 8. 退出世界后合规切换运行网关模式
	var case_switch := _dispatch("world_gateway", "SWITCH_GATEWAY_MODE", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_E2E",
		"slot_id": "SLOT_99"
	}, token, account_identifier)
	var passed_n8: bool = case_switch.success

	# 9 & 10. 退出账号并获取账号首页脱敏模型
	var case_logout := _dispatch("account", "LOGOUT_ACCOUNT", {}, token, account_identifier)
	var case_home := _dispatch("account", "GET_ACCOUNT_HOME_VIEW_MODEL", {}, "", "")
	var passed_n9_10: bool = case_logout.success and case_home.success and not bool(case_home.data.get("session_active", true)) \
		and int(case_home.data.get("known_account_count", -1)) == 0

	# 11. 匿名公共协议拒绝停机，由本机宿主窗口关闭入口完成退出。
	var public_quit := _dispatch("lifecycle", "REQUEST_GRACEFUL_SHUTDOWN", {}, "", "")
	var public_quit_rejected := not public_quit.success and GameBootstrap.is_assembled()
	var host_quit := GameLifecycleService.request_host_window_close()
	var passed_11: bool = public_quit_rejected and host_quit.success and bool(host_quit.to_dto().get("can_exit_process", false)) and not GameBootstrap.is_assembled()

	_teardown_env()
	var passed: bool = passed_n1 and passed_n2 and passed_n3 and passed_n4 and passed_n5 and passed_n6_n7 and passed_n8 and passed_n9_10 and passed_11
	return TestCase.make_result("TC-CHAIN-01: 全 11 环纯协议端到端流转", passed, {
		"ok_1": passed_n1, "ok_2": passed_n2, "ok_3": passed_n3, "ok_4": passed_n4,
		"prologue_advance_error": case_adv.error_code,
		"prologue_replay_error": replay.error_code,
		"prologue_replay_matches": JSON.stringify(replay.data) == JSON.stringify(case_adv.data),
		"prologue_conflict_error": conflict.error_code,
		"prologue_recovered_step": recovered_step,
		"prologue_step_after_replay": after_replay.data.get("step_index", -1),
		"ok_5": passed_n5, "ok_6_7": passed_n6_n7, "ok_8": passed_n8, "ok_9_10": passed_n9_10, "ok_11": passed_11
	})

## TC-CHAIN-02: EventPacket 双载荷兼容 + 专用信道分流隔离 + 零残留注销
static func test_chain_02_event_packet_dual_payload_and_channel_isolation() -> Dictionary:
	_setup_env()

	var snapshot_hits: Array[Dictionary] = []
	var wallet_hits: Array[Dictionary] = []
	var stat_hits: Array[Dictionary] = []
	var clock_hits: Array[Dictionary] = []
	var prologue_hits: Array[int] = [0]
	var world_hits: Array[int] = [0]

	var on_snapshot := func(event_packet: EventPacket) -> void:
		snapshot_hits.append(EventPacket.extract_payload_dict(event_packet))
		if event_packet.payload_dto != null and event_packet.payload_data == null:
			snapshot_hits.append({"dto_only_ok": true})
	var on_wallet := func(next_event_packet: EventPacket) -> void:
		var wallet_data: Dictionary = EventPacket.extract_payload_dict(next_event_packet)
		wallet_hits.append(wallet_data)
	var on_prologue := func(_event_packet: Variant) -> void:
		prologue_hits[0] += 1
	var on_world := func(_next_event_packet: Variant) -> void:
		world_hits[0] += 1
	var on_stat := func(alt_event_packet: EventPacket) -> void:
		stat_hits.append(EventPacket.extract_payload_dict(alt_event_packet))
	var on_clock := func(extra_event_packet: EventPacket) -> void:
		clock_hits.append(EventPacket.extract_payload_dict(extra_event_packet))

	var tokens := AuthoritativeHudSyncService.subscribe_hud_channels(
		on_snapshot, on_wallet, on_prologue, on_world, on_stat, on_clock
	)

	var snapshot_bundle := AuthoritativeHudSyncService.get_authoritative_snapshot({
		"account_id": "ACC_SIG", "character_id": "CHAR_SIG", "character_name": "SigHero"
	})
	AuthoritativeHudSyncService.publish_hud_snapshot(snapshot_bundle)
	AuthoritativeHudSyncService.publish_stat_mutation("CHAR_SIG", "STR", 10.0, 12.0, "TRAIN")
	AuthoritativeHudSyncService.publish_wallet_mutation("ACC_SIG", "gold", 100, 350, "QUEST")
	AuthoritativeHudSyncService.publish_clock_tick(WorldCalendarEnvironmentResolver.resolve_environment(1, 2, 3, 8, 1))

	# 广播无关通用事件（不应误触发 on_prologue 与 on_world_entered）
	EventBusCore.get_instance().emit_domain_event("account.login_succeeded", {"account_id": "ACC_SIG"})
	EventBusCore.get_instance().emit_domain_event("prologue.step_advanced", {"step": 1})
	EventBusCore.get_instance().emit_domain_event("world_gateway.world_entered", {"world_id": "WORLD_01"})

	AuthoritativeHudSyncService.unsubscribe_hud_channels(tokens)
	# 注销后不再接收后续推送
	AuthoritativeHudSyncService.publish_wallet_mutation("ACC_SIG", "gold", 350, 500, "AFTER_UNSUB")

	var envelope_passed: bool = snapshot_hits.size() == 2 and bool(snapshot_hits[1].get("dto_only_ok", false))
	var wallet_passed: bool = wallet_hits.size() == 1 \
		and str(wallet_hits[0].get("currency_type", "")) == "gold" \
		and int(wallet_hits[0].get("new_amount", 0)) == 350 \
		and not wallet_hits[0].has("current_gold")
	var split_passed: bool = stat_hits.size() == 1 and clock_hits.size() == 1 and prologue_hits[0] == 1 and world_hits[0] == 1

	_teardown_env()
	return TestCase.make_result("TC-CHAIN-02: EventPacket强类型单源DTO与四信道精准分流隔离", envelope_passed and wallet_passed and split_passed)

## TC-CHAIN-03: 序章交接 L3 属性与出生点无损透传至探索态 HUD
static func test_chain_03_prologue_handoff_l3_attrs_and_location_continuity() -> Dictionary:
	_setup_env()

	var gateway := WorldGatewayFSM.new("ACC_HANDOFF_01")
	gateway.enter_gateway()
	gateway.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [{"slot_id": "SLOT_H_01", "is_first_creation": true}], "WORLD_DEFAULT_SP_01", "SLOT_H_01")
	gateway.attach_ready_character("CHAR_H_01")

	var handoff := PrologueHandoffDTO.new()
	handoff.account_id = "ACC_HANDOFF_01"
	handoff.character_id = "CHAR_H_01"
	handoff.character_name = "Lancelot"
	handoff.race_id = "ELF"
	handoff.initial_gold = 320
	handoff.assigned_start_location_id = "SILVER_CITADEL"
	handoff.allocated_attributes = {"STR": 18.5, "INT": 24.0}

	var call_outcome := gateway.handoff_prologue_to_world_exploration(handoff)
	var snapshot_bundle: AuthoritativeHudSnapshotDTO = call_outcome.get("snapshot", null)
	var pulled := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()

	var attributes_passed: bool = snapshot_bundle != null and is_equal_approx(float(snapshot_bundle.attribute_values.get("INT", 0.0)), 24.0)
	var location_passed: bool = snapshot_bundle != null and snapshot_bundle.current_location_id == "SILVER_CITADEL" and pulled.current_location_id == "SILVER_CITADEL"
	var gold_passed: bool = snapshot_bundle != null and snapshot_bundle.wallet_gold == 320 and pulled.wallet_gold == 320

	_teardown_env()
	return TestCase.make_result("TC-CHAIN-03: 序章交接L3属性与出生点无损透传至探索态HUD", attributes_passed and location_passed and gold_passed)

## TC-CHAIN-04: 主页 HUD 常驻后端服务真实溯源与脏标节流推送
static func test_chain_04_resident_hud_dirty_throttling_and_source_parity() -> Dictionary:
	_setup_env()

	var captured_snaps: Array[int] = [0]
	var on_snapshot := func(_event_packet: Variant) -> void:
		captured_snaps[0] += 1
	var session_token := EventBusCore.get_instance().on_channel(EventChannelDefinition.HUD_STATUS_SNAPSHOT, on_snapshot)

	WorldSessionRuntimeService.activate_world_session({
		"account_id": "ACC_HUD_LIVE",
		"world_id": "W_LIVE",
		"slot_id": "SLOT_LIVE",
		"character_id": "CHAR_LIVE",
		"character_name": "Kael",
		"wallet_gold": 100,
		"unallocated_potential_points": 2,
		"unread_mail_count": 0
	}, true, 1000)

	# 在同一节流窗口内连续触发多次突变（间隔 < 50ms 配置窗口）：全量快照应被节流合并
	var snaps_after_init := captured_snaps[0]
	for slot_index in range(5):
		WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": 10}, 1000 + slot_index * 5, false)
	var snaps_during_throttle := captured_snaps[0] - snaps_after_init

	# 超过 50ms 节流窗口后刷新
	WorldSessionRuntimeService.flush_hud_sync_if_dirty(1100, false)
	var snaps_after_window := captured_snaps[0] - snaps_after_init

	var pulled := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	# 验证无硬编码假值（5 / 1），严格与真实会话一致
	var parity_passed: bool = pulled.unallocated_potential_points == 2 and pulled.unread_mail_count == 0 and pulled.wallet_gold == 150
	var throttle_passed: bool = snaps_after_init == 1 and snaps_during_throttle == 0 and snaps_after_window == 1

	session_token.unbind()
	_teardown_env()
	return TestCase.make_result("TC-CHAIN-04: 主页HUD常驻服务真实溯源与脏标节流", parity_passed and throttle_passed)

## TC-CHAIN-05: ESC 退回网关严禁以 3 字段空壳覆盖既有真实存档
static func test_chain_05_esc_exit_blocks_three_field_stub_overwrite() -> Dictionary:
	_setup_env()

	var slot_id := "SLOT_GUARD_05"
	var real_save_data := {
		"account": {"account_id": "ACC_GUARD_05", "character": "Arthur"},
		"world_navigation": {"world_id": "W_GUARD", "day": 12},
		"inventory": {"items": ["EXCALIBUR"]}
	}
	var init_save := SaveDataAccessLayer.save_game(slot_id, real_save_data)
	var init_passed: bool = bool(init_save.get("success", false))

	var gateway := WorldGatewayFSM.new("ACC_GUARD_05")
	gateway.enter_gateway()
	gateway.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [{"slot_id": slot_id, "is_first_creation": false, "bound_character_id": "CHAR_G5"}], "WORLD_DEFAULT_SP_01", slot_id)
	gateway.enter_world()
	# 模拟意外丢失全部提供者（仅网关上下文仍绑定真实 slot_id）
	WorldSessionRuntimeService.deactivate_world_session()
	SaveDataAccessLayer.reset_for_tests()

	var bad_request := UnifiedProtocolFactory.create_human_request(
		"world_state", "ESC_EXIT_TO_GATEWAY", {"slot_id": slot_id, "auto_save": true}, "", "ACC_GUARD_05", "CHAR_G5"
	)
	var bad_response := EscMenuBackendService.handle_esc_action(bad_request, gateway)
	var stub_blocked: bool = (not bad_response.success) and bad_response.error_code == "ERR_INCOMPLETE_SAVE_BLOCKED"

	# 验证磁盘原完整档案毫发无损（绝不被 {slot_id, account_id, saved_at} 覆写）
	var reload := SaveDataAccessLayer.load_game(slot_id)
	var reloaded_data: Dictionary = reload.get("data", {})
	var intact_passed: bool = bool(reload.get("success", false)) and reloaded_data.has("inventory") and reloaded_data.has("account")

	_teardown_env()
	return TestCase.make_result("TC-CHAIN-05: ESC退回网关严禁3字段空壳覆盖真实存档", init_passed and stub_blocked and intact_passed)

## TC-CHAIN-06: 活跃世界严禁热切换网关模式，退出世界后同步模式闸门并刷新探针
static func test_chain_06_active_world_blocks_hot_swap_and_exit_refreshes_probe() -> Dictionary:
	_setup_env()

	var case_registry := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_switch_user",
		"password_plain": "SwitchPass123",
		"device_fingerprint": "FP_SW",
		"auto_login": true
	})
	var account_identifier := String(case_registry.data.get("account_id", ""))
	var token := String(case_registry.data.get("session_token", ""))
	_dispatch("world_gateway", "ENTER_GATEWAY", {}, token, account_identifier)
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_SW",
		"slot_id": "SLOT_SW_01"
	}, token, account_identifier)

	var gateway := WorldSessionRuntimeService.get_gateway() as WorldGatewayFSM
	gateway.attach_ready_character("CHAR_SW_01")
	gateway.enter_world()

	# 活跃世界内强行热切换模式 -> 必须拦截
	var hot_response := _dispatch("world_gateway", "SWITCH_GATEWAY_MODE", {
		"target_mode": WorldGatewayModel.GameMode.MULTIPLAYER
	}, token, account_identifier)
	var hot_blocked: bool = (not hot_response.success) and hot_response.error_code == "ERR_HOT_SWAP_BLOCKED_IN_ACTIVE_WORLD"

	# 退出世界返回网关 -> RuntimeModeGate 恢复 SINGLE_PLAYER 且探针报告已刷新
	RuntimeModeGate.set_mode(RuntimeModeGate.Mode.ONLINE)
	var exit_response := _dispatch("world_gateway", "EXIT_WORLD_TO_GATEWAY", {"auto_save": false}, token, account_identifier)
	var probe_refreshed: bool = not (exit_response.data.get("probe_reports", {}) as Dictionary).is_empty()
	var gate_reset: bool = RuntimeModeGate.is_single_player()

	# 退出后合规重选单机网关模式
	var sw_response := _dispatch("world_gateway", "SWITCH_GATEWAY_MODE", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_SW",
		"slot_id": "SLOT_SW_01"
	}, token, account_identifier)

	_teardown_env()
	return TestCase.make_result("TC-CHAIN-06: 活跃态禁切网关与退世界模式闸门及探针刷新", hot_blocked and exit_response.success and probe_refreshed and gate_reset and sw_response.success)

## TC-CHAIN-07: 会话令牌内存掩码托管、LOGOUT_ACCOUNT 吊销拦截与首页脱敏模型
static func test_chain_07_session_token_vault_masking_and_logout_revocation() -> Dictionary:
	_setup_env()

	var case_registry := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_vault_user",
		"password_plain": "VaultPass123",
		"device_fingerprint": "FP_VAULT",
		"auto_login": true
	})
	var account_identifier := String(case_registry.data.get("account_id", ""))
	var token := String(case_registry.data.get("session_token", ""))
	var meta := AuthService.get_session_masked_metadata(token)
	var masked_passed: bool = bool(meta.get("has_masked_token", false)) and not bool(meta.get("revoked", true))

	var case_logout := _dispatch("account", "LOGOUT_ACCOUNT", {}, token, account_identifier)
	var after_meta := AuthService.get_session_masked_metadata(token)
	var wiped_passed: bool = bool(after_meta.get("revoked", false)) and not bool(after_meta.get("has_masked_token", true))

	# 注销后复用旧令牌发起网关操作 -> 必须被鉴权门禁拦截 ERR_UNAUTHORIZED
	var stale_response := _dispatch("world_gateway", "ENTER_GATEWAY", {}, token, account_identifier)
	var blocked_passed: bool = (not stale_response.success) and stale_response.error_code == "ERR_UNAUTHORIZED"

	# 账号首页查询不泄密
	var home_response := _dispatch("account", "GET_ACCOUNT_HOME_VIEW_MODEL", {}, "", "")
	var known: Array = home_response.data.get("known_accounts", [])
	var local_recent := AccountHomeViewModelBuilder.get_local_recent_accounts()
	var stale_home := _dispatch("account", "GET_ACCOUNT_HOME_VIEW_MODEL", {}, token, account_identifier)
	var leak_free: bool = home_response.success and known.is_empty() and not stale_home.success \
		and not local_recent.is_empty() and not local_recent[0].has("password_hash_sha256") \
		and not local_recent[0].has("token_masked")

	_teardown_env()
	return TestCase.make_result("TC-CHAIN-07: 令牌内存脱敏与注销拦截防复发", masked_passed and case_logout.success and wiped_passed and blocked_passed and leak_free)

## TC-CHAIN-08: 生命周期诚实停机失败（require_save_success=true）vs force_quit 降级
static func test_chain_08_honest_shutdown_failure_vs_force_quit_degradation() -> Dictionary:
	_setup_env()

	# 1. 要求存档必成且非强退，在无提供者的无效空档下请求停机 -> 必须失败并进入 STOP_FAILED
	var strict_request := GameShutdownDTO.Request.new()
	strict_request.target_save_slot = "SLOT_EMPTY_STRICT"
	strict_request.save_before_quit = true
	strict_request.require_save_success = true
	strict_request.force_quit = false
	var strict_response := GameLifecycleService.execute_graceful_shutdown(strict_request)
	var strict_failed_honestly: bool = (not strict_response.success) \
		and (not strict_response.is_save_completed) \
		and strict_response.failed_stage == "flush_saves" \
		and strict_response.current_phase == GameLifecycleModel.LifecyclePhase.STOP_FAILED \
		and GameBootstrap.is_assembled()

	# 2. 复位生命周期后改用 force_quit = true -> 记入 degraded_resources 并允许完成清理
	GameLifecycleManager.reset_for_test()
	var force_request := GameShutdownDTO.Request.new()
	force_request.target_save_slot = "SLOT_EMPTY_FORCE"
	force_request.save_before_quit = true
	force_request.require_save_success = true
	force_request.force_quit = true
	var force_response := GameLifecycleService.execute_graceful_shutdown(force_request)
	var force_degraded_passed: bool = force_response.success \
		and (not force_response.is_save_completed) \
		and force_response.degraded_resources.has("flush_saves") \
		and force_response.current_phase == GameLifecycleModel.LifecyclePhase.STOPPED \
		and (not GameBootstrap.is_assembled())

	_teardown_env()
	return TestCase.make_result("TC-CHAIN-08: 生命周期诚实停机失败与强退降级契约", strict_failed_honestly and force_degraded_passed)

## TC-CHAIN-09: 双轮启动-会话-解体全系统对称零污染校验
static func test_chain_09_double_cycle_bootstrap_teardown_symmetry() -> Dictionary:
	_setup_env()

	# 第一轮运行并产生会话与世界状态
	WorldSessionRuntimeService.activate_world_session({
		"account_id": "ACC_CYCLE_1", "world_id": "WORLD_01", "slot_id": "SLOT_C1",
		"character_id": "CHAR_C1", "character_name": "CycleOne", "wallet_gold": 999
	}, false)
	HumanControlLeaseManager.renew_human_lease("ACC_CYCLE_1", 7)
	var td_outcome := GameBootstrap.teardown()
	var teared_list: Array = td_outcome.get("teared_down_subsystems", [])

	# 第二轮重装前校验全系统纯净初态
	var clean_after_td: bool = not GameBootstrap.is_assembled() \
		and not WorldSessionRuntimeService.has_active_world() \
		and not WorldSessionRuntimeService.has_authenticated_session() \
		and not HumanControlLeaseManager.is_lease_active() \
		and not PrologueCutscenePort.has_runner() \
		and PrologueCutscenePort.get_last_receipt().is_empty() \
		and teared_list.has("world_session_runtime") \
		and teared_list.has("save_data_access_layer")

	var reassemble := GameBootstrap.assemble()
	var second_cycle_clean: bool = bool(reassemble.get("success", false)) \
		and WorldSessionRuntimeService.get_active_slot_id().is_empty() \
		and PrologueCutscenePort.has_runner()

	_teardown_env()
	return TestCase.make_result("TC-CHAIN-09: 双轮启动与对称解体零残余污染校验", clean_after_td and second_cycle_clean)

## TC-CHAIN-10: 高频信封池化 ADV-PRF-002 借还严格守恒与确定性压测
static func test_chain_10_protocol_pool_and_deterministic_high_freq_conservation() -> Dictionary:
	_setup_env()

	var rng := DeterministicRNG.new(20261110)
	for slot_index in range(1000):
		var request_envelope := UnifiedProtocolFactory.borrow_request_envelope()
		request_envelope.request_id = "REQ_POOL_%d" % slot_index
		request_envelope.domain = "world_state"
		request_envelope.action_type = "PULL_HUD_SNAPSHOT"
		request_envelope.lease_nonce = rng.randi_range(1, 10000)
		var response_envelope := UnifiedProtocolFactory.borrow_response_envelope()
		response_envelope.request_id = request_envelope.request_id
		response_envelope.success = true
		response_envelope.data["seq"] = slot_index
		UnifiedProtocolFactory.recycle_response_envelope(response_envelope)
		UnifiedProtocolFactory.recycle_request_envelope(request_envelope)

	var stats := UnifiedProtocolFactory.get_pool_stats()
	var conserved: bool = int(stats.get("req_borrowed", -1)) == 0 \
		and int(stats.get("resp_borrowed", -1)) == 0 \
		and int(stats.get("req_pooled", 0)) > 0 \
		and int(stats.get("resp_pooled", 0)) > 0

	_teardown_env()
	return TestCase.make_result("TC-CHAIN-10: 高频信封池化ADV-PRF-002借还守恒与确定性压测", conserved, stats)

## TC-CHAIN-11: 同步桥接信封池平衡与单次哈希鉴权等价校验
static func test_chain_11_bridge_pool_and_auth_parity() -> Dictionary:
	_setup_env()
	var registry_instance := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_hero_auth_11",
		"password_plain": "SecretPass999",
		"device_fingerprint": "FP_CHAIN_11",
		"auto_login": true
	})
	var account_id := String(registry_instance.data.get("account_id", ""))
	var session_token := String(registry_instance.data.get("session_token", ""))
	var flat_reply := RealProtocolBridge.dispatch_flat("world_state", "PULL_HUD_SNAPSHOT", {})
	var pool_stats := UnifiedProtocolFactory.get_pool_stats()
	var single_valid := AuthService.validate_session_request(session_token, account_id, true)
	AuthService.revoke_token(session_token)
	var single_revoked := AuthService.validate_session_request(session_token, account_id, true)
	var passed: bool = bool(flat_reply.get("success", false)) \
		and int(pool_stats.get("req_borrowed", -1)) == 0 \
		and bool(single_valid.get("success", false)) \
		and bool(single_revoked.get("revoked_or_expired", false))
	_teardown_env()
	return TestCase.make_result("TC-CHAIN-11: 同步桥接池守恒与单次哈希鉴权一致性", passed)

## TC-CHAIN-12: 后端 ESC 状态完备性、战时禁退与暂停复位、越权登出隔离及无引导装配停机清场
static func test_chain_12_backend_esc_pause_guard_logout_isolation_and_shutdown_cleanup() -> Dictionary:
	_setup_env()

	var case_registry := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_hardening_12",
		"password_plain": "HardPass123",
		"device_fingerprint": "FP_CHAIN_12",
		"auto_login": true
	})
	var account_identifier := String(case_registry.data.get("account_id", ""))
	var token := String(case_registry.data.get("session_token", ""))
	_dispatch("world_gateway", "ENTER_GATEWAY", {}, token, account_identifier)
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_12",
		"slot_id": "SLOT_12",
		"create_if_missing": true
	}, token, account_identifier)
	var case_character := _dispatch("character_creation", "CREATE_AUTHORITATIVE_CHARACTER", {
		"world_id": "WORLD_CHAIN_12",
		"slot_id": "SLOT_12",
		"slot_index": 12,
		"character_name": "HardenedHero",
		"request_seed": 202612
	}, token, account_identifier)
	var character_identifier := String(case_character.data.get("character_id", ""))
	_dispatch("prologue", "COMPLETE_PROLOGUE", {}, token, account_identifier, character_identifier)

	# 1. ESC_GET_MENU_STATE 包含暂停/恢复契约动作、can_exit 与 hud_summary
	var menu_response := _dispatch("world_state", "ESC_GET_MENU_STATE", {}, token, account_identifier, character_identifier)
	var allowed: Array = menu_response.data.get("allowed_actions", [])
	var hud_summary: Dictionary = menu_response.data.get("hud_summary", {})
	var passed_menu: bool = menu_response.success and allowed.has("ESC_PAUSE_GAME") and allowed.has("ESC_RESUME_GAME") \
		and bool(menu_response.data.get("can_exit", false)) \
		and String(hud_summary.get("character_id", "")) == character_identifier

	# 2. ESC_PAUSE_GAME -> 战时(in_combat=true)拦截 ESC_EXIT_TO_GATEWAY -> 解锁战斗后退网关同步恢复 RUNNING
	var pause_response := _dispatch("world_state", "ESC_PAUSE_GAME", {}, token, account_identifier, character_identifier)
	var passed_paused: bool = pause_response.success and int(GameLifecycleManager.get_instance().get_current_phase()) == GameLifecycleModel.LifecyclePhase.PAUSED
	WorldSessionRuntimeService.set_guard_flags(true, false, false)
	var combat_exit_response := _dispatch("world_state", "ESC_EXIT_TO_GATEWAY", {"slot_id": "SLOT_12", "auto_save": true}, token, account_identifier, character_identifier)
	var passed_combat_blocked: bool = (not combat_exit_response.success) and combat_exit_response.error_code == SaveReadinessGuard.ERR_CANNOT_SAVE_IN_COMBAT \
		and WorldSessionRuntimeService.has_active_world()

	WorldSessionRuntimeService.set_guard_flags(false, false, false)
	var exit_response := _dispatch("world_state", "ESC_EXIT_TO_GATEWAY", {"slot_id": "SLOT_12", "auto_save": true}, token, account_identifier, character_identifier)
	var passed_exit_resumed: bool = exit_response.success and not WorldSessionRuntimeService.has_active_world() \
		and int(GameLifecycleManager.get_instance().get_current_phase()) == GameLifecycleModel.LifecyclePhase.RUNNING

	# 3. 越权失败 LOGOUT_ACCOUNT 不得破坏有效会话与网关
	var bad_logout_request := UnifiedProtocolFactory.create_human_request("account", "LOGOUT_ACCOUNT", {}, token, "ACC_WRONG_OWNER")
	var bad_logout_response := AccountProtocolHandler.dispatch(bad_logout_request, WorldSessionRuntimeService.get_gateway())
	var passed_logout_isolated: bool = (not bad_logout_response.success) and WorldSessionRuntimeService.has_authenticated_session() \
		and WorldSessionRuntimeService.get_gateway() != null and bool(AuthService.validate_token(token, account_identifier).get("success", false))

	# 4. 活跃会话拒绝匿名停机，当前会话仍可执行停机并撤销自身凭据。
	var anonymous_shutdown := _dispatch("lifecycle", "REQUEST_GRACEFUL_SHUTDOWN", {"save_before_quit": false})
	var passed_anonymous_shutdown_rejected := not anonymous_shutdown.success and WorldSessionRuntimeService.has_authenticated_session()
	var shut_response := _dispatch("lifecycle", "REQUEST_GRACEFUL_SHUTDOWN", {"save_before_quit": false}, token, account_identifier)
	var passed_shutdown_wipe: bool = passed_anonymous_shutdown_rejected and shut_response.success \
		and bool(shut_response.data.get("can_exit_process", false)) \
		and (not WorldSessionRuntimeService.has_authenticated_session()) \
		and WorldSessionRuntimeService.get_gateway() == null \
		and (not HumanControlLeaseManager.is_lease_active()) \
		and (not bool(AuthService.validate_token(token).get("success", true)))

	_teardown_env()
	var passed: bool = passed_menu and passed_paused and passed_combat_blocked and passed_exit_resumed and passed_logout_isolated and passed_shutdown_wipe
	return TestCase.make_result("TC-CHAIN-12: 后端ESC完备性、战时禁退与暂停复位、登出隔离及停机清场", passed, {
		"ok_menu": passed_menu,
		"ok_paused": passed_paused,
		"ok_combat_blocked": passed_combat_blocked,
		"ok_exit_resumed": passed_exit_resumed,
		"ok_logout_isolated": passed_logout_isolated,
		"ok_shutdown_wipe": passed_shutdown_wipe
	})
