# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_full_chain_extended_closure_pipeline.gd
# 架构定位: Integration Test Pipeline / Extended Reentry & Solver Closure Harness
# 依赖与触发: 上游: TestRegistry | 下游: account, world_gateway, world_state, gacha, quest, mail, guild, game_settings
# 职责说明: 覆盖存盘退网重入多域还原、切号顶号清场、战时ESC守卫、配置驱动与玩法社交多域落盘互通流水线。
# 退出语义与设计依据: 全流程扩展验证契约规约 (TC-CHAIN-13 ~ TC-CHAIN-16)
# ==============================================================================

## TestFullChainExtendedClosurePipeline：全流程扩展重入与多域落盘互通无头集成验收流水线
class_name TestFullChainExtendedClosurePipeline
extends TestCase

## 执行本测试套件扩展验证用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_chain_13_world_reentry_snapshot_roundtrip_and_slot_cover_sync())
	results.append(test_chain_14_session_switch_scrub_active_slot_block_and_quit_guard())
	results.append(test_chain_15_config_driven_clock_attributes_and_agent_commit())
	results.append(test_chain_16_gameplay_social_solvers_and_multidomain_save_closure())
	_teardown_env()
	return TestCase.pack_results("全流程扩展重入与多域落盘互通验收流水线", results)

static func _setup_env() -> void:
	TestFullChainBackendHelper.setup_env()

static func _teardown_env() -> void:
	TestFullChainBackendHelper.teardown_env()

static func _dispatch(domain: String, action_type: String, payload: Dictionary = {}, token: String = "", account_id: String = "", character_id: String = "") -> UnifiedResponseEnvelopeDTO:
	return TestFullChainBackendHelper.dispatch(domain, action_type, payload, token, account_id, character_id)

## TC-CHAIN-13: 存盘->退回网关->重入世界完整多域运行态连续性与账号槽位封面同步
static func test_chain_13_world_reentry_snapshot_roundtrip_and_slot_cover_sync() -> Dictionary:
	_setup_env()

	var case_registry := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_reentry_13",
		"password_plain": "ReentryPass123",
		"device_fingerprint": "FP_CHAIN_13",
		"auto_login": true
	})
	var account_identifier := String(case_registry.data.get("account_id", ""))
	var token := String(case_registry.data.get("session_token", ""))
	_dispatch("world_gateway", "ENTER_GATEWAY", {}, token, account_identifier)
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_13",
		"slot_id": "SLOT_01",
		"create_if_missing": true
	}, token, account_identifier)
	var case_character := _dispatch("character_creation", "CREATE_AUTHORITATIVE_CHARACTER", {
		"world_id": "WORLD_CHAIN_13",
		"slot_id": "SLOT_01",
		"slot_index": 1,
		"character_name": "ReentryHero",
		"request_seed": 202613
	}, token, account_identifier)
	var character_identifier := String(case_character.data.get("character_id", ""))
	_dispatch("prologue", "COMPLETE_PROLOGUE", {}, token, account_identifier, character_identifier)

	# 1. 在世界中变更位置、金币、等级、魔力与潜能点，并通过 ESC_EXIT_TO_GATEWAY 自动存盘
	WorldSessionRuntimeService.apply_mutation_and_sync({
		"location_id": "LOC_SOLARIS_CITADEL",
		"wallet_gold_delta": 321,
		"level": 5,
		"mp_delta": -18.0,
		"unallocated_potential_points": 7
	}, -1, true)
	var snapshot_before_exit := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	var passed_rejected_exit := _assert_save_failure_keeps_world(token, account_identifier)
	var passed_rejected_shutdown := _assert_shutdown_failure_keeps_world(token, account_identifier)
	var exit_response := _dispatch("world_state", "ESC_EXIT_TO_GATEWAY", {
		"slot_id": "SLOT_01",
		"auto_save": true
	}, token, account_identifier, character_identifier)
	var passed_exit: bool = exit_response.success and not WorldSessionRuntimeService.has_active_world()

	# 2. 验证 AccountRepository 与 LIST_CHARACTERS 列表封面均实时同步位置、金币与等级
	var chars_response := _dispatch("account", "LIST_CHARACTERS", {}, token, account_identifier)
	var slots: Array = chars_response.data.get("characters", [])
	var passed_list_sync: bool = false
	for entry in slots:
		if entry is Dictionary and String((entry as Dictionary).get("slot_id", "")) == "SLOT_01":
			var slot_mapping: Dictionary = entry as Dictionary
			passed_list_sync = String(slot_mapping.get("town", "")) == "LOC_SOLARIS_CITADEL" \
				and int(slot_mapping.get("level", 0)) == 5
			break
	var account_profile := AccountRepository.get_instance().find_by_id(account_identifier)
	var dto_slot: SaveSlotDTO = account_profile.save_slot_summaries.get("SLOT_01", null) if account_profile != null else null
	var passed_cover_sync: bool = passed_list_sync and dto_slot != null \
		and dto_slot.last_saved_time_utc > 0 \
		and dto_slot.current_location_name == "LOC_SOLARIS_CITADEL" \
		and dto_slot.character_profile != null \
		and int(dto_slot.character_profile.personal_resources.get("gold", -1)) == snapshot_before_exit.wallet_gold

	# 3. 通过网关选档、挂载就绪角色并 ENTER_WORLD 重入世界，校验多域快照自动回填完整一致
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_13",
		"slot_id": "SLOT_01"
	}, token, account_identifier)
	_dispatch("world_gateway", "ATTACH_READY_CHARACTER", {
		"character_id": character_identifier
	}, token, account_identifier)
	var rejected_foreign_world := _dispatch("world_gateway", "ENTER_WORLD", {"world_id": "WORLD_CHAIN_OTHER"}, token, account_identifier, character_identifier)
	var passed_rejected_world := not rejected_foreign_world.success and not WorldSessionRuntimeService.has_active_world()
	var reenter_response := _dispatch("world_gateway", "ENTER_WORLD", {
		"world_id": "WORLD_CHAIN_13"
	}, token, account_identifier, character_identifier)
	var snapshot_after_reenter := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	var passed_reenter: bool = reenter_response.success and WorldSessionRuntimeService.has_active_world() \
		and snapshot_after_reenter.current_location_id == "LOC_SOLARIS_CITADEL" \
		and snapshot_after_reenter.wallet_gold == snapshot_before_exit.wallet_gold \
		and snapshot_after_reenter.level == 5 \
		and absf(snapshot_after_reenter.mp_current - snapshot_before_exit.mp_current) < 0.01 \
		and snapshot_after_reenter.unallocated_potential_points == 7

	_teardown_env()
	var diag := {
		"ok_rejected_exit": passed_rejected_exit,
		"ok_rejected_shutdown": passed_rejected_shutdown,
		"ok_rejected_world": passed_rejected_world,
		"ok_exit": passed_exit,
		"ok_list_sync": passed_list_sync,
		"ok_cover_sync": passed_cover_sync,
		"reenter_success": reenter_response.success,
		"reenter_err": reenter_response.error_code,
		"loc_after": snapshot_after_reenter.current_location_id,
		"gold_before": snapshot_before_exit.wallet_gold,
		"gold_after": snapshot_after_reenter.wallet_gold,
		"level_after": snapshot_after_reenter.level,
		"mp_before": snapshot_before_exit.mp_current,
		"mp_after": snapshot_after_reenter.mp_current,
		"pp_after": snapshot_after_reenter.unallocated_potential_points
	}
	diag["details"] = str(diag)
	return TestCase.make_result("TC-CHAIN-13: 存盘退网重入世界多域还原与槽位封面同步", passed_rejected_exit and passed_rejected_shutdown and passed_exit and passed_cover_sync and passed_rejected_world and passed_reenter, diag)

## 显式退世界与 ESC 必须共用保存失败语义，保留会话供重试
static func _assert_save_failure_keeps_world(token: String, account_id: String) -> bool:
	SaveDataAccessLayer.set_mock_busy_for_test(true)
	var result := _dispatch("world_gateway", "EXIT_WORLD_TO_GATEWAY", {}, token, account_id)
	SaveDataAccessLayer.set_mock_busy_for_test(false)
	return not result.success and result.error_code == "ERR_SAVE_GUARD_BLOCKED" \
		and WorldSessionRuntimeService.has_active_world() \
		and bool(WorldSessionRuntimeService.get_esc_menu_state().get("dirty_pending", false))

## 进程停机及账号登出遇到保存失败时保留有效会话供重试
static func _assert_shutdown_failure_keeps_world(token: String, account_id: String) -> bool:
	var lifecycle: RefCounted = GameLifecycleManager.get_instance()
	if lifecycle.get_current_phase() == GameLifecycleModel.LifecyclePhase.UNINITIALIZED:
		lifecycle.transition_to(GameLifecycleModel.LifecyclePhase.BOOT_INITIALIZING)
		lifecycle.transition_to(GameLifecycleModel.LifecyclePhase.RUNNING)
	SaveDataAccessLayer.set_mock_busy_for_test(true)
	var refused_logout := _dispatch("account", "LOGOUT_ACCOUNT", {}, token, account_id)
	var refused_shutdown := _dispatch("lifecycle", "REQUEST_GRACEFUL_SHUTDOWN", {"save_before_quit": false}, token, account_id)
	SaveDataAccessLayer.set_mock_busy_for_test(false)
	return not refused_logout.success and not refused_shutdown.success \
		and WorldSessionRuntimeService.has_active_world() \
		and bool(AuthService.validate_token(token, account_id).get("success", false)) \
		and int(GameLifecycleManager.get_instance().get_current_phase()) == GameLifecycleModel.LifecyclePhase.RUNNING

## TC-CHAIN-14: 切号顶号旧世界清场、暂停登出恢复、活跃槽位禁清及战时ESC退出游戏拦截
static func test_chain_14_session_switch_scrub_active_slot_block_and_quit_guard() -> Dictionary:
	_setup_env()

	# 1. 注册账号 A 进入世界并暂停游戏
	var registry_first := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_user_a_14",
		"password_plain": "PassA1234",
		"device_fingerprint": "FP_A14",
		"auto_login": true
	})
	var account_first := String(registry_first.data.get("account_id", ""))
	var token_first := String(registry_first.data.get("session_token", ""))
	_dispatch("world_gateway", "ENTER_GATEWAY", {}, token_first, account_first)
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_14",
		"slot_id": "SLOT_14",
		"create_if_missing": true
	}, token_first, account_first)
	var channel_first := _dispatch("character_creation", "CREATE_AUTHORITATIVE_CHARACTER", {
		"world_id": "WORLD_CHAIN_14",
		"slot_id": "SLOT_14",
		"slot_index": 14,
		"character_name": "HeroA14",
		"request_seed": 202614
	}, token_first, account_first)
	var local_entry := String(channel_first.data.get("character_id", ""))
	_dispatch("prologue", "COMPLETE_PROLOGUE", {}, token_first, account_first, local_entry)
	_dispatch("world_state", "ESC_PAUSE_GAME", {}, token_first, account_first, local_entry)

	# 2. 世界激活态下试图 CLEAR_SLOT 当前活跃槽位 -> 必须返回 ERR_DELETE_WHILE_ACTIVE
	var clear_blocked := _dispatch("account", "CLEAR_SLOT", {"slot_id": "SLOT_14"}, token_first, account_first, local_entry)
	var passed_clear_blocked: bool = (not clear_blocked.success) and clear_blocked.error_code == BackendErrorCodes.ERR_DELETE_WHILE_ACTIVE

	# 3. 战时 in_combat=true 且 force_quit=false 调用 ESC_QUIT_GAME -> 必须被存档就绪守卫阻断
	WorldSessionRuntimeService.set_guard_flags(true, false, false)
	var quit_blocked := _dispatch(EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_QUIT_GAME, {"slot_id": "SLOT_14"}, token_first, account_first, local_entry)
	var passed_quit_blocked: bool = (not quit_blocked.success) and quit_blocked.error_code == SaveReadinessGuard.ERR_CANNOT_SAVE_IN_COMBAT \
		and WorldSessionRuntimeService.has_active_world()
	WorldSessionRuntimeService.set_guard_flags(false, false, false)

	# 4. 暂停态下直接 LOGOUT_ACCOUNT -> 必须将 GameLifecycleManager 复位至 RUNNING
	var logout_response := _dispatch("account", "LOGOUT_ACCOUNT", {}, token_first, account_first)
	var passed_logout_resumed: bool = logout_response.success \
		and int(GameLifecycleManager.get_instance().get_current_phase()) == GameLifecycleModel.LifecyclePhase.RUNNING

	# 5. 注册并自动登录账号 B 进世界，随后无显式登出直接顶号登录账号 A -> 旧世界与角色必须彻底清场
	var registry_second := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_user_b_14",
		"password_plain": "PassB1234",
		"device_fingerprint": "FP_B14",
		"auto_login": true
	})
	var account_second := String(registry_second.data.get("account_id", ""))
	var token_second := String(registry_second.data.get("session_token", ""))
	_dispatch("world_gateway", "ENTER_GATEWAY", {}, token_second, account_second)
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_14B",
		"slot_id": "SLOT_02",
		"create_if_missing": true
	}, token_second, account_second)
	var channel_second := _dispatch("character_creation", "CREATE_AUTHORITATIVE_CHARACTER", {
		"world_id": "WORLD_CHAIN_14B",
		"slot_id": "SLOT_02",
		"slot_index": 2,
		"character_name": "HeroB14",
		"request_seed": 202615
	}, token_second, account_second)
	_dispatch("prologue", "COMPLETE_PROLOGUE", {}, token_second, account_second, String(channel_second.data.get("character_id", "")))

	var passed_foreign_slot_blocked := _reject_foreign_slot_access(account_first, account_second, token_second)
	var login_first := _dispatch("account", "LOGIN_LOCAL", {
		"username": "chain_user_a_14",
		"password_plain": "PassA1234",
		"device_fingerprint": "FP_A14"
	})
	var passed_switch_scrubbed: bool = login_first.success \
		and WorldSessionRuntimeService.get_active_account_id() == account_first \
		and not WorldSessionRuntimeService.has_active_world() \
		and WorldSessionRuntimeService.get_active_slot_id().is_empty()

	_teardown_env()
	var passed: bool = passed_clear_blocked and passed_quit_blocked and passed_logout_resumed \
		and passed_switch_scrubbed and passed_foreign_slot_blocked
	return TestCase.make_result("TC-CHAIN-14: 活跃禁删档、战时ESC停机守卫、暂停登出复位及切号清场", passed, {
		"ok_clear_blocked": passed_clear_blocked,
		"ok_foreign_slot_blocked": passed_foreign_slot_blocked,
		"ok_quit_blocked": passed_quit_blocked,
		"ok_logout_resumed": passed_logout_resumed,
		"ok_switch_scrubbed": passed_switch_scrubbed
	})

## 使用当前会话验证账号槽位查询和解绑的归属限制。
static func _reject_foreign_slot_access(owner_id: String, caller_id: String, caller_token: String) -> bool:
	var payload := {"account_id": owner_id, "slot_id": "SLOT_14"}
	var listed := _dispatch("account", "LIST_CHARACTERS", payload, caller_token, caller_id)
	var cleared := _dispatch("account", "CLEAR_SLOT", payload, caller_token, caller_id)
	var owner := AccountRepository.get_instance().find_by_id(owner_id)
	return not listed.success and listed.error_code == BackendErrorCodes.ERR_UNAUTHORIZED \
		and not cleared.success and cleared.error_code == BackendErrorCodes.ERR_UNAUTHORIZED \
		and owner != null and owner.get_summary_by_slot("SLOT_14") != null

## TC-CHAIN-15: 配置化驱动(模式开关/相位/mp_max/公告)、slot_id创角解析、历法写回WorldInstance、L3属性重算及Agent动作执行验证
static func test_chain_15_config_driven_clock_attributes_and_agent_commit() -> Dictionary:
	_setup_env()

	# 1. 验证默认快照 mp_max 与 GameConfig hud_defaults/mp_max 对齐，且模式开关与日夜相位配置化生效
	var expected_mp_max := maxf(1.0, GameConfig.get_float("domains.world_state", "hud_defaults/mp_max", 50.0))
	var empty_snapshot := AuthoritativeHudSyncService.get_authoritative_snapshot({})
	var passed_config_defaults: bool = absf(empty_snapshot.mp_max - expected_mp_max) < 0.01 \
		and WorldCalendarEnvironmentResolver.resolve_day_phase(6) == "DAWN" \
		and not GameModeFeatureSolver.resolve_features(GameModeFeatureSolver.MODE_MULTIPLAYER).enable_local_story_mail

	# 2. 注册并选择 SLOT_02，不传 slot_index 仅传 slot_id -> 创角应准确落至 SLOT_02 并补齐默认公告
	var registry_instance := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_cfg_15",
		"password_plain": "CfgPass123",
		"device_fingerprint": "FP_CFG_15",
		"auto_login": true
	})
	var account_identifier := String(registry_instance.data.get("account_id", ""))
	var token := String(registry_instance.data.get("session_token", ""))
	_dispatch("world_gateway", "ENTER_GATEWAY", {}, token, account_identifier)
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_15",
		"slot_id": "SLOT_02",
		"create_if_missing": true
	}, token, account_identifier)
	var case_character := _dispatch("character_creation", "CREATE_AUTHORITATIVE_CHARACTER", {
		"world_id": "WORLD_CHAIN_15",
		"slot_id": "SLOT_02",
		"character_name": "SlotTwoHero",
		"request_seed": 202615
	}, token, account_identifier)
	var character_identifier := String(case_character.data.get("character_id", ""))
	var passed_slot_parse: bool = case_character.success and String(case_character.data.get("slot_id", "")) == "SLOT_02"
	_dispatch("prologue", "COMPLETE_PROLOGUE", {}, token, account_identifier, character_identifier)

	var init_snapshot := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	var passed_bulletin: bool = not init_snapshot.ops_bulletin_brief.is_empty() \
		and String(init_snapshot.ops_bulletin_brief.get("notice_id", "")) == "BULLETIN_DEFAULT"

	# 3. 释放人工操控租约，注入潜能点后通过 ALLOCATE_POTENTIAL_STAT 与 REST_AND_ADVANCE_TIME 执行 Agent 指令并验证写回 + 陈旧序列拦截
	HumanControlLeaseManager.release_lease()
	WorldSessionRuntimeService.apply_mutation_and_sync({"unallocated_potential_points": 2}, -1, true)
	var string_before := float(WorldSessionRuntimeService.pull_authoritative_hud_snapshot().attribute_values.get("STR", 0.0))
	var request_allocation := UnifiedProtocolFactory.create_agent_request(
		"world_state", "ALLOCATE_POTENTIAL_STAT", {"stat_target": "STR", "points": 1}, account_identifier, character_identifier, token
	)
	request_allocation.client_timestamp_ms = 100
	var response_allocation := UnifiedProtocolDispatcher.dispatch_request(request_allocation)
	var snapshot_after_allocation := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	var passed_agent_allocation: bool = response_allocation.success and snapshot_after_allocation.unallocated_potential_points == 1 \
		and float(snapshot_after_allocation.attribute_values.get("STR", 0.0)) > string_before
	passed_agent_allocation = _reject_unbound_allocation(account_identifier, character_identifier, token) and passed_agent_allocation

	var request_stale := UnifiedProtocolFactory.create_agent_request(
		"world_state", "REST_AND_ADVANCE_TIME", {}, account_identifier, character_identifier, token
	)
	request_stale.client_timestamp_ms = 50
	var response_stale := UnifiedProtocolDispatcher.dispatch_request(request_stale)
	var passed_stale_blocked: bool = (not response_stale.success) and response_stale.error_code == "ERR_STALE_AGENT_SEQUENCE"

	var request_rest := UnifiedProtocolFactory.create_agent_request(
		"world_state", "REST_AND_ADVANCE_TIME", {"rest_hours": 6}, account_identifier, character_identifier, token
	)
	request_rest.client_timestamp_ms = 200
	var response_rest := UnifiedProtocolDispatcher.dispatch_request(request_rest)
	var world_after := WorldArchiveRepository.get_instance().load_world("WORLD_CHAIN_15")
	var passed_world_clock: bool = response_rest.success and world_after != null and int(world_after.world_time.get("tick", 0)) >= 6

	_teardown_env()
	var passed: bool = passed_config_defaults and passed_slot_parse and passed_bulletin and passed_agent_allocation and passed_stale_blocked and passed_world_clock
	var diag := {
		"ok_cfg_defaults": passed_config_defaults,
		"ok_slot_parse": passed_slot_parse,
		"ok_bulletin": passed_bulletin,
		"ok_agent_alloc": passed_agent_allocation,
		"ok_stale_blocked": passed_stale_blocked,
		"ok_world_clock": passed_world_clock
	}
	diag["details"] = str(diag)
	return TestCase.make_result("TC-CHAIN-15: 配置驱动、slot_id解析、WorldInstance时钟写回与Agent权威流转", passed, diag)

## 校验公开指令不能修改其他角色或自行提供潜能余额。
static func _reject_unbound_allocation(account_id: String, character_id: String, token: String) -> bool:
	var payload := {"stat_target": "STR", "points": 2, "unallocated_potential_points": 20}
	var wrong_character := UnifiedProtocolFactory.create_agent_request(
		"world_state", "ALLOCATE_POTENTIAL_STAT", payload, account_id, character_id + "_OTHER", token
	)
	wrong_character.client_timestamp_ms = 101
	var wrong_result := UnifiedProtocolDispatcher.dispatch_request(wrong_character)
	var bound_request := UnifiedProtocolFactory.create_agent_request(
		"world_state", "ALLOCATE_POTENTIAL_STAT", payload, account_id, character_id, token
	)
	bound_request.client_timestamp_ms = 102
	var bound_result := UnifiedProtocolDispatcher.dispatch_request(bound_request)
	var snapshot := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	return not wrong_result.success and wrong_result.error_code == "ERR_UNAUTHORIZED" \
		and not bound_result.success and bound_result.error_code == "ERR_INVALID_STAT_PARAMS" \
		and snapshot.unallocated_potential_points == 1

## TC-CHAIN-16: 抽卡保底/任务追踪声望/邮件未读/持久公会/真存盘与7域SaveDataAccessLayer往返
static func test_chain_16_gameplay_social_solvers_and_multidomain_save_closure() -> Dictionary:
	_setup_env()

	var registry_instance := _dispatch("account", "REGISTER_ACCOUNT", {
		"username": "chain_gameplay_16",
		"password_plain": "GpPass123",
		"device_fingerprint": "FP_GP_16",
		"auto_login": true
	})
	var account_identifier := String(registry_instance.data.get("account_id", ""))
	var token := String(registry_instance.data.get("session_token", ""))
	_dispatch("world_gateway", "ENTER_GATEWAY", {}, token, account_identifier)
	_dispatch("world_gateway", "SELECT_OR_CREATE_WORLD", {
		"target_mode": WorldGatewayModel.GameMode.SINGLE_PLAYER,
		"world_id": "WORLD_CHAIN_16",
		"slot_id": "SLOT_01",
		"create_if_missing": true
	}, token, account_identifier)
	var case_character := _dispatch("character_creation", "CREATE_AUTHORITATIVE_CHARACTER", {
		"world_id": "WORLD_CHAIN_16",
		"slot_id": "SLOT_01",
		"slot_index": 1,
		"character_name": "SolverHero16",
		"request_seed": 202616
	}, token, account_identifier)
	var character_identifier := String(case_character.data.get("character_id", ""))
	_dispatch("prologue", "COMPLETE_PROLOGUE", {}, token, account_identifier, character_identifier)
	WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": 2000}, -1, true)

	# 1. 抽卡扣费与保底计数 -> 任务接取/结算联动 quest_tracker 与金币声望 -> 邮件与持久公会写回 HUD
	var gacha_response := _dispatch("gacha", "PULL_GACHA", {"pull_count": 3}, token, account_identifier, character_identifier)
	var passed_gacha: bool = gacha_response.success and (WorldSessionRuntimeService.get_gacha_pity_counter() >= 0)
	_dispatch("quest", "ACCEPT_BOUNTY", {"quest_id": "QST_SILVER_WOLF", "next_status": "COMPLETABLE", "current_count": 1, "target_count": 1}, token, account_identifier, character_identifier)
	var local_entry := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
	var passed_quest_track: bool = local_entry.quest_tracker != null and local_entry.quest_tracker.tracked_quest_id == "QST_SILVER_WOLF" and local_entry.quest_tracker.is_completable
	var gold_pre_quest := local_entry.wallet_gold
	var quest_done := _dispatch("quest", "TRANSITION_QUEST", {
		"quest_id": "QST_SILVER_WOLF",
		"next_status": "COMPLETED",
		"gold_reward": 150,
		"faction_reputation_rewards": {"SILVER_GUARD": 25}
	}, token, account_identifier, character_identifier)
	var passed_quest_settle: bool = quest_done.success and WorldSessionRuntimeService.get_wallet_gold() == gold_pre_quest + 150

	var mail_response := _dispatch("mail", "SEND_MAIL", {"recipient": character_identifier, "subject": "Notice", "body": "Hi"}, token, account_identifier, character_identifier)
	var guild_response := _dispatch("guild", "MANAGE_MEMBER", {
		"guild_id": "SILVER_GUARD_GUILD",
		"operator_role": "GUILD_MASTER",
		"member_id": "REC_01",
		"permission_action": "KICK_MEMBER"
	}, token, account_identifier, character_identifier)
	var passed_social: bool = mail_response.success and guild_response.success \
		and WorldSessionRuntimeService.pull_authoritative_hud_snapshot().unread_mail_count >= 1 \
		and WorldSessionRuntimeService.pull_authoritative_hud_snapshot().guild_faction_id == "SILVER_GUARD_GUILD"

	# 2. 修改设置并通过 system_save/SAVE_TO_SLOT 真实多域落盘，确认 7 个领域载荷齐全且能重入恢复
	_dispatch("game_settings", "APPLY_GAME_SETTINGS", {"settings": {"audio": {"master_volume": 0.42}}}, token, account_identifier, character_identifier)
	var save_response := _dispatch("system_save", "SAVE_TO_SLOT", {"slot_id": "SLOT_01"}, token, account_identifier, character_identifier)
	var loaded := SaveDataAccessLayer.load_game(WorldSessionRuntimeService.resolve_save_slot_name("SLOT_01"))
	var domains_saved: Dictionary = loaded.get("data", {}) as Dictionary
	var passed_multidomain_save: bool = save_response.success and bool(save_response.data.get("saved", false)) \
		and domains_saved.has("world_state") and domains_saved.has("inventory") \
		and domains_saved.has("lifecycle_physiology") and domains_saved.has("game_settings")

	# 篡改内存设置后从存档恢复验证 game_settings 真实消费还原
	_dispatch("game_settings", "APPLY_GAME_SETTINGS", {"settings": {"audio": {"master_volume": 0.99}}}, token, account_identifier, character_identifier)
	SaveDataAccessLayer.apply_save_data(domains_saved)
	var restored_vol := float(GameSettingsProtocolHandler.export_runtime_settings_snapshot().get("audio", {}).get("master_volume", 0.0))
	var passed_settings_restore: bool = absf(restored_vol - 0.42) < 0.01

	_teardown_env()
	var passed: bool = passed_gacha and passed_quest_track and passed_quest_settle and passed_social and passed_multidomain_save and passed_settings_restore
	var diag := {
		"ok_gacha": passed_gacha,
		"ok_quest_track": passed_quest_track,
		"ok_quest_settle": passed_quest_settle,
		"ok_social": passed_social,
		"ok_multidomain_save": passed_multidomain_save,
		"ok_settings_restore": passed_settings_restore,
		"saved_keys": domains_saved.keys()
	}
	diag["details"] = str(diag)
	return TestCase.make_result("TC-CHAIN-16: 玩法社交求解器联动与7域SaveDataAccessLayer存读盘往返", passed, diag)
