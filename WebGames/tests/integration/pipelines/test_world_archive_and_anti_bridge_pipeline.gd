# ==============================================================================
# 模块归属: 集成测试流水线 (Tests · 自动化测试框架)
# 文件路径: res://tests/integration/pipelines/test_world_archive_and_anti_bridge_pipeline.gd
# 架构定位: Integration Test Pipeline / Security & World Archive Harness 跨域依赖: 上游: world_gateway,
# world_state | 下游: EventBus | 配置: config/domains/world_gateway/core.json
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 验证单机世界档案独立落盘与自愈、角色死亡世界连续性、模式探针诊断、防越权守卫与全量内存清理
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 业务域第一性原理与气密级防越权安全验收契约
# ==============================================================================

## TestWorldArchiveAndAntiBridgePipeline：验证单机世界档案独立落盘与自愈、角色死亡世界连续性、模式探针诊断、防越权守卫与全量内存清理
class_name TestWorldArchiveAndAntiBridgePipeline
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array = []
	results.append(test_world_archive_multi_instance_and_recovery())
	results.append(test_character_demise_and_chronicle_monotonicity())
	results.append(test_mode_readiness_probe_diagnostics())
	results.append(test_anti_bridge_hot_swap_blocking())
	results.append(test_anti_bridge_slot_poisoning_blocking())
	results.append(test_anti_bridge_network_mute_violation())
	results.append(test_gateway_memory_scrubbing_and_session_reset())

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	var all_passed := true
	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1
		else:
			all_passed = false

	return {
		"domain": "World Archive & Anti-Bridge Security Pipeline",
		"all_passed": all_passed,
		"passed_count": passed_count,
		"total_count": results.size(),
		"results": results
	}

## TC-WAB-01: 单机世界多档案独立创建、时空推进与原子落盘自愈
static func test_world_archive_multi_instance_and_recovery() -> Dictionary:
	var repository_instance := WorldArchiveRepository.get_instance()
	var sandbox_directory := "user://test_sandbox_wab_01/"
	repository_instance.set_custom_root_dir(sandbox_directory)
	repository_instance.set_custom_catalog_path(sandbox_directory + "world_catalog.json")
	repository_instance.load_all()

	# 1. 独立创建两份单机世界档案
	var outcome_w1: Dictionary = repository_instance.create_world("WORLD_SP_ALPHA", "卡拉尔·黎明界", 1001)
	var outcome_w2: Dictionary = repository_instance.create_world("WORLD_SP_BETA", "卡拉尔·暮色界", 2002)
	var create_passed: bool = bool(outcome_w1.get("success", false)) and bool(outcome_w2.get("success", false)) \
		and repository_instance.has_world("WORLD_SP_ALPHA") and repository_instance.has_world("WORLD_SP_BETA")

	# 2. 独立时空推进断言（ALPHA 前进 25 tick，BETA 保持 0 tick）
	var inst1: WorldInstance = repository_instance.load_world("WORLD_SP_ALPHA")
	var inst2: WorldInstance = repository_instance.load_world("WORLD_SP_BETA")
	var load_passed: bool = inst1 != null and inst2 != null

	if inst1 != null:
		inst1.advance_world_time(25)
		repository_instance.save_world(inst1)
		repository_instance.save_world(inst1)

	var reloaded_w1: WorldInstance = repository_instance.load_world("WORLD_SP_ALPHA")
	var reloaded_w2: WorldInstance = repository_instance.load_world("WORLD_SP_BETA")
	var advance_passed: bool = reloaded_w1 != null and reloaded_w2 != null \
		and int(reloaded_w1.world_time.get("tick", 0)) == 25 \
		and int(reloaded_w2.world_time.get("tick", 0)) == 0

	# 3. 原子落盘自愈断言（删除主档，利用 .bak 备份文件原子修复装载）
	var state_file := repository_instance.get_world_dir("WORLD_SP_ALPHA") + "world_state.json"
	var bak_file := state_file + ".bak"
	var bak_exists: bool = FileAccess.file_exists(bak_file)
	if FileAccess.file_exists(state_file):
		DirAccess.remove_absolute(state_file)

	var healed_instance: WorldInstance = repository_instance.load_world("WORLD_SP_ALPHA")
	var heal_passed: bool = bak_exists and healed_instance != null and int(healed_instance.world_time.get("tick", 0)) == 25

	# 清理沙箱测试数据
	repository_instance.delete_world("WORLD_SP_ALPHA")
	repository_instance.delete_world("WORLD_SP_BETA")
	WorldArchiveRepository.reset_for_tests()

	var passed: bool = create_passed and load_passed and advance_passed and heal_passed
	return {
		"test": "TC-WAB-01: 单机世界多档案独立创建、时空推进与原子落盘自愈",
		"passed": passed
	}

## TC-WAB-02: 角色死亡后世界状态连续性与历史片段只增断言
static func test_character_demise_and_chronicle_monotonicity() -> Dictionary:
	var repository_instance := WorldArchiveRepository.get_instance()
	var sandbox_directory := "user://test_sandbox_wab_02/"
	repository_instance.set_custom_root_dir(sandbox_directory)
	repository_instance.set_custom_catalog_path(sandbox_directory + "world_catalog.json")
	repository_instance.load_all()

	repository_instance.create_world("WORLD_CONTINUITY_01", "因果连续界", 3003)
	var instance: WorldInstance = repository_instance.load_world("WORLD_CONTINUITY_01")
	var init_passed: bool = instance != null

	# 1. 推进初始世界时间并记录角色冒险历史
	if instance != null:
		instance.advance_world_time(40)
		instance.append_history_fragment({"event": "hero_entered", "character_id": "CHAR_VALIANT", "day": instance.world_time.get("day", 1)})
		repository_instance.save_world(instance)

	var tick_before_death: int = int(instance.world_time.get("tick", 0)) if instance != null else 0

	# 2. 模拟角色死亡：世界时钟单调推进，追加消亡历史片段
	if instance != null:
		instance.advance_world_time(10)
		instance.append_history_fragment({"event": "hero_demise", "character_id": "CHAR_VALIANT", "tick": instance.world_time.get("tick", 0)})
		repository_instance.save_world(instance)

	# 3. 重新加载世界档案：验证时间连续单调递增，历史编年史只增不改
	var reloaded: WorldInstance = repository_instance.load_world("WORLD_CONTINUITY_01")
	var continuity_passed: bool = reloaded != null \
		and int(reloaded.world_time.get("tick", 0)) == tick_before_death + 10 \
		and reloaded.history_fragments.size() == 2 \
		and str(reloaded.history_fragments[0].get("event", "")) == "hero_entered" \
		and str(reloaded.history_fragments[1].get("event", "")) == "hero_demise"

	# 清理沙箱
	repository_instance.delete_world("WORLD_CONTINUITY_01")
	WorldArchiveRepository.reset_for_tests()

	var passed: bool = init_passed and continuity_passed
	return {
		"test": "TC-WAB-02: 角色死亡后世界状态连续性与历史片段只增断言",
		"passed": passed
	}

## TC-WAB-03: 模式探针诊断能力与单机磁盘/联机灰度健康报告断言
static func test_mode_readiness_probe_diagnostics() -> Dictionary:
	# 1. 单机本地存储环境就绪诊断
	var sp_report: ModeReadinessReportDTO = ModeReadinessProbe.probe_single_player_environment()
	var sp_passed: bool = sp_report != null \
		and sp_report.mode == WorldGatewayModel.GameMode.SINGLE_PLAYER \
		and sp_report.is_ready \
		and sp_report.status_code == "READY" \
		and sp_report.capabilities.has("local_storage")

	# 2. 联机模式白名单放行诊断（MP_TESTER_01 在 core.json 白名单内）
	var mp_whitelisted: ModeReadinessReportDTO = ModeReadinessProbe.probe_multiplayer_environment("MP_TESTER_01")
	var mana_wl_passed: bool = mp_whitelisted != null \
		and mp_whitelisted.mode == WorldGatewayModel.GameMode.MULTIPLAYER \
		and mp_whitelisted.is_ready \
		and mp_whitelisted.status_code == "READY" \
		and mp_whitelisted.latency_ms > 0

	# 3. 联机模式非白名单拦截诊断
	var mp_regular: ModeReadinessReportDTO = ModeReadinessProbe.probe_multiplayer_environment("REGULAR_USER_99")
	var mana_registry_passed: bool = mp_regular != null \
		and mp_regular.mode == WorldGatewayModel.GameMode.MULTIPLAYER \
		and not mp_regular.is_ready \
		and mp_regular.status_code == "FEATURE_DISABLED"

	# 4. 全域并行探测
	var all_reports: Dictionary = ModeReadinessProbe.probe_all_modes("MP_TESTER_01")
	var all_passed: bool = all_reports.has("single_player") and all_reports.has("multiplayer")

	# 5. 联机只读扩展桩检查
	var realms := RemoteRealmDirectoryProvider.list_realms("MP_TESTER_01")
	var realms_passed: bool = not realms.is_empty() and realms[0].has("realm_id") and realms[0].has("ping_ms")

	var passed: bool = sp_passed and mana_wl_passed and mana_registry_passed and all_passed and realms_passed
	return {
		"test": "TC-WAB-03: 模式探针诊断能力与单机磁盘/联机灰度健康报告断言",
		"passed": passed
	}

## TC-WAB-04: 防越权守卫拦截跨模式热切换 (Anti-Hot-Swap)
static func test_anti_bridge_hot_swap_blocking() -> Dictionary:
	var fsm := WorldGatewayFSM.new("ACC_HOTSWAP_01")
	fsm.enter_gateway()

	# 1. 正常选择单机模式
	var selection_sp: Dictionary = fsm.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [])
	var sp_passed: bool = bool(selection_sp.get("success", false)) and fsm.context.selected_mode == WorldGatewayModel.GameMode.SINGLE_PLAYER

	# 2. 未退网关清空，直接热切换至联机模式：必须被防越权守卫拦截
	var hot_swap_outcome: Dictionary = fsm.select_mode(WorldGatewayModel.GameMode.MULTIPLAYER, {}, [])
	var hot_swap_blocked: bool = not bool(hot_swap_outcome.get("success", false)) \
		and str(hot_swap_outcome.get("error_code", "")) == AntiBridgeGuard.SECURITY_ERR_CROSS_MODE_HOT_SWAP

	# 3. 直接调用 AntiBridgeGuard 静态防护接口
	var direct_guard := AntiBridgeGuard.validate_mode_transition(
		WorldGatewayModel.GatewayPhase.MODE_SELECTED,
		WorldGatewayModel.GatewayPhase.MODE_SELECTED,
		WorldGatewayModel.GameMode.SINGLE_PLAYER,
		WorldGatewayModel.GameMode.MULTIPLAYER
	)
	var direct_blocked: bool = not bool(direct_guard.get("allowed", true)) \
		and str(direct_guard.get("error_code", "")) == AntiBridgeGuard.SECURITY_ERR_CROSS_MODE_HOT_SWAP

	var passed: bool = sp_passed and hot_swap_blocked and direct_blocked
	fsm.exit_to_gateway()
	RuntimeModeGate.reset_for_tests()
	return {
		"test": "TC-WAB-04: 防越权守卫拦截跨模式热切换 (Anti-Hot-Swap)",
		"passed": passed
	}

## TC-WAB-05: 防越权守卫拦截单机槽位跨界渗透联机 (Anti-Slot-Poisoning)
static func test_anti_bridge_slot_poisoning_blocking() -> Dictionary:
	# 1. 直接校验亲和性阻断
	var aff_outcome := AntiBridgeGuard.validate_slot_mode_affinity(
		WorldGatewayModel.GameMode.SINGLE_PLAYER,
		WorldGatewayModel.GameMode.MULTIPLAYER
	)
	var aff_blocked: bool = not bool(aff_outcome.get("allowed", true)) \
		and str(aff_outcome.get("error_code", "")) == AntiBridgeGuard.SECURITY_ERR_SLOT_MODE_POISONING

	# 2. 路由解算器拦截单机槽位渗透联机
	var sp_slot := SaveSlotStateDTO.new()
	sp_slot.slot_id = "SLOT_SP_01"
	sp_slot.bound_world_id = "WORLD_DEFAULT_SP_01"
	var route_outcome := GameModeRoutingSolver.resolve_mode_entry(
		"MP_TESTER_01",
		WorldGatewayModel.GameMode.MULTIPLAYER,
		{},
		[sp_slot],
		{},
		"",
		"SLOT_SP_01"
	)
	var solver_blocked: bool = not route_outcome.success \
		and route_outcome.error_code == AntiBridgeGuard.SECURITY_ERR_SLOT_MODE_POISONING

	var passed: bool = aff_blocked and solver_blocked
	return {
		"test": "TC-WAB-05: 防越权守卫拦截单机槽位跨界渗透联机 (Anti-Slot-Poisoning)",
		"passed": passed
	}

## TC-WAB-06: 防越权守卫拦截单机模式下的联机信道广播 (Network Mute)
static func test_anti_bridge_network_mute_violation() -> Dictionary:
	# 1. 单机模式下尝试广播远程信道被拦截
	var res1 := AntiBridgeGuard.validate_network_channel_discipline(WorldGatewayModel.GameMode.SINGLE_PLAYER, "network.packet_in")
	var res2 := AntiBridgeGuard.validate_network_channel_discipline(WorldGatewayModel.GameMode.SINGLE_PLAYER, "mp.player_sync")
	var res3 := AntiBridgeGuard.validate_network_channel_discipline(WorldGatewayModel.GameMode.SINGLE_PLAYER, "realm.broadcast")

	var r1_blocked: bool = not bool(res1.get("allowed", true)) and str(res1.get("error_code", "")) == AntiBridgeGuard.SECURITY_ERR_NETWORK_MUTE_VIOLATION
	var r2_blocked: bool = not bool(res2.get("allowed", true)) and str(res2.get("error_code", "")) == AntiBridgeGuard.SECURITY_ERR_NETWORK_MUTE_VIOLATION
	var r3_blocked: bool = not bool(res3.get("allowed", true)) and str(res3.get("error_code", "")) == AntiBridgeGuard.SECURITY_ERR_NETWORK_MUTE_VIOLATION

	# 2. 单机合法领域信道放行
	var ok1 := AntiBridgeGuard.validate_network_channel_discipline(WorldGatewayModel.GameMode.SINGLE_PLAYER, "world.time_advanced")
	var ok2 := AntiBridgeGuard.validate_network_channel_discipline(WorldGatewayModel.GameMode.SINGLE_PLAYER, "world_gateway.entered")
	var legal_passed: bool = bool(ok1.get("allowed", false)) and bool(ok2.get("allowed", false))

	var passed: bool = r1_blocked and r2_blocked and r3_blocked and legal_passed
	return {
		"test": "TC-WAB-06: 防越权守卫拦截单机模式下的联机信道广播 (Network Mute)",
		"passed": passed
	}

## TC-WAB-07: 网关 exit_to_gateway 内存全量清理与会话重置隔离
static func test_gateway_memory_scrubbing_and_session_reset() -> Dictionary:
	var fsm := WorldGatewayFSM.new("ACC_SCRUB_01")
	fsm.enter_gateway()
	fsm.select_mode(WorldGatewayModel.GameMode.SINGLE_PLAYER, {}, [])
	fsm.attach_ready_character("CHAR_SCRUB_HERO")

	var pre_scrub_passed: bool = fsm.context.selected_mode == WorldGatewayModel.GameMode.SINGLE_PLAYER \
		and not fsm.context.active_character_id.is_empty() \
		and not fsm.context.selected_world_id.is_empty()

	# 触发内存全量清理
	var scrub_outcome: Dictionary = fsm.exit_to_gateway()
	var scrub_passed: bool = bool(scrub_outcome.get("success", false)) \
		and fsm.context.current_phase == WorldGatewayModel.GatewayPhase.GATEWAY_ENTERED \
		and fsm.context.selected_mode == WorldGatewayModel.GameMode.UNSELECTED \
		and fsm.context.selected_slot_id.is_empty() \
		and fsm.context.selected_world_id.is_empty() \
		and fsm.context.active_character_id.is_empty()

	# 清理重置后，模式已回归 UNSELECTED，此时重新选择其他模式不再受热切换阻断
	var flags := GameModeRoutingSolver.load_default_canary_flags()
	var reselect_outcome: Dictionary = fsm.select_mode(WorldGatewayModel.GameMode.MULTIPLAYER, flags, [])
	var reselect_allowed_or_routed: bool = str(reselect_outcome.get("error_code", "")) != AntiBridgeGuard.SECURITY_ERR_CROSS_MODE_HOT_SWAP

	var passed: bool = pre_scrub_passed and scrub_passed and reselect_allowed_or_routed
	return {
		"test": "TC-WAB-07: 网关 exit_to_gateway 内存全量清理与会话重置隔离",
		"passed": passed
	}
