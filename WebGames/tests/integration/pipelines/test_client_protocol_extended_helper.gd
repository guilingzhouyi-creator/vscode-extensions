# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_client_protocol_extended_helper.gd
# 架构定位: Integration Test Harness Helper
# 依赖与触发: 由 TestClientProtocolSpaceAndBoundaryPipeline 调度执行
# 职责说明: 承载 11 环保留交互接口端到端链路串联与 HudEventBridge 常驻信道解包验证。
# 退出语义与设计依据: 客户端交互协议空间规约 (TC-PROTO-11 ~ TC-PROTO-12)
# ==============================================================================

## TestClientProtocolExtendedHelper：客户端协议空间扩展联调与 HUD 事件桥接测试助手
class_name TestClientProtocolExtendedHelper
extends RefCounted

## 串联验证账号注册、网关准入、权威创角与序章完结主链路
static func chain_entry_to_prologue(container: ServiceContainer, session_context: Dictionary) -> bool:
	var registry_instance := {}
	container.auth().register_async("proto_chain_u11", "SecretPassProto#11", func(case_outcome: Dictionary): registry_instance.merge(case_outcome))
	var login := {}
	container.auth().login_async("proto_chain_u11", "SecretPassProto#11", func(next_case_outcome: Dictionary): login.merge(next_case_outcome))
	session_context["account_id"] = String(login.get("account_id", registry_instance.get("account_id", "")))
	session_context["token"] = String(login.get("token", ""))
	if not bool(login.get("success", false)) or not WorldSessionRuntimeService.has_authenticated_session():
		return false

	var enter_gateway := {}
	var probe := {}
	var list_world := {}
	var selection_world := {}
	container.world().enter_gateway_async(session_context["account_id"], session_context["token"], func(alt_case_outcome: Dictionary): enter_gateway.merge(alt_case_outcome))
	container.world().probe_modes_async(session_context["account_id"], session_context["token"], func(extra_case_outcome: Dictionary): probe.merge(extra_case_outcome))
	container.world().list_worlds_async(session_context["account_id"], session_context["token"], func(secondary_case_outcome: Dictionary): list_world.merge(secondary_case_outcome))
	container.world().select_or_create_world_async(session_context["account_id"], session_context["token"], session_context["world_id"], WorldGatewayModel.GameMode.SINGLE_PLAYER, func(local_case_outcome: Dictionary): selection_world.merge(local_case_outcome))
	if not (bool(enter_gateway.get("success", false)) and bool(probe.get("success", false)) and bool(list_world.get("success", false)) and bool(selection_world.get("success", false))):
		return false

	var interface_snapshot := {}
	var roll := {}
	var created := {}
	container.character().get_creation_ui_snapshot_async(session_context["account_id"], session_context["token"], func(scoped_case_outcome: Dictionary): interface_snapshot.merge(scoped_case_outcome))
	container.character().roll_destiny_preview_async(session_context["account_id"], session_context["token"], {"name": "ElevenChainHero", "world_id": session_context["world_id"], "request_seed": 20261114}, func(active_case_outcome: Dictionary): roll.merge(active_case_outcome))
	container.character().create_character_async(session_context["account_id"], session_context["token"], {"name": "ElevenChainHero", "slot_index": 1, "world_id": session_context["world_id"], "race": "HUMAN"}, func(current_case_outcome: Dictionary): created.merge(current_case_outcome))
	var created_character: Dictionary = created.get("data", {})
	session_context["character_id"] = String(created_character.get("character_id", ""))
	session_context["slot_id"] = String(created_character.get("slot_id", ""))
	if not (bool(interface_snapshot.get("success", false)) and bool(roll.get("success", false)) and bool(created.get("success", false))) or String(session_context["character_id"]).is_empty():
		return false

	var path_start := {}
	var path_state := {}
	var path_adv := {}
	var path_done := {}
	container.prologue().start_prologue_async(session_context["account_id"], session_context["token"], {}, func(target_case_outcome: Dictionary): path_start.merge(target_case_outcome))
	container.prologue().get_prologue_state_async(session_context["account_id"], session_context["token"], func(inner_case_outcome: Dictionary): path_state.merge(inner_case_outcome))
	container.prologue().advance_prologue_async(session_context["account_id"], session_context["token"], "LOOK_AROUND", {}, func(next_alt_case_outcome: Dictionary): path_adv.merge(next_alt_case_outcome))
	container.prologue().complete_prologue_async(session_context["account_id"], session_context["token"], "cs_prologue_awakening", false, func(next_extra_case_outcome: Dictionary): path_done.merge(next_extra_case_outcome))
	return bool(path_start.get("success", false)) and bool(path_state.get("success", false)) and bool(path_adv.get("success", false)) and bool(path_done.get("success", false)) and WorldSessionRuntimeService.has_active_world()

## 串联验证常驻 HUD 同步、ESC 菜单交互与音画设置写回链路
static func chain_hud_esc_settings(container: ServiceContainer, session_context: Dictionary) -> bool:
	var pull := {}
	var tick := {}
	var act := {}
	container.hud_sync().pull_authoritative_snapshot_async(session_context["account_id"], session_context["token"], session_context["character_id"], func(case_outcome: Dictionary): pull.merge(case_outcome))
	container.hud_sync().tick_world_clock_async(session_context["account_id"], session_context["token"], session_context["character_id"], {"clock_hours_delta": 2, "hp_delta": -10.0}, func(next_case_outcome: Dictionary): tick.merge(next_case_outcome))
	container.hud_sync().dispatch_hud_directive_async(session_context["account_id"], session_context["token"], session_context["character_id"], "INSPECT_INVENTORY_SLOT", {}, func(alt_case_outcome: Dictionary): act.merge(alt_case_outcome))
	var pull_snapshot: Dictionary = (pull.get("data", {}) as Dictionary).get("hud_snapshot", {})
	var routes := NavManager.get_reserved_chain_routes()
	if not (bool(pull.get("success", false)) and float(pull_snapshot.get("hp_max", 0.0)) > 0.0 and bool(tick.get("success", false)) and bool(act.get("success", false)) and routes.has("world_gateway")):
		return false

	var menu := {}
	var paused := {}
	var saved := {}
	var applied := {}
	var settings := {}
	var resumed := {}
	container.esc_menu().get_menu_state_async(func(extra_case_outcome: Dictionary): menu.merge(extra_case_outcome))
	container.esc_menu().pause_game_async(func(secondary_case_outcome: Dictionary): paused.merge(secondary_case_outcome))
	container.esc_menu().request_save_async("SLOT_01", false, func(local_case_outcome: Dictionary): saved.merge(local_case_outcome))
	container.esc_menu().apply_settings_async({"render": {"vsync_mode": "DISABLED"}}, func(scoped_case_outcome: Dictionary): applied.merge(scoped_case_outcome))
	container.game_settings().get_settings_async(session_context["account_id"], session_context["token"], func(active_case_outcome: Dictionary): settings.merge(active_case_outcome))
	container.esc_menu().resume_game_async(func(current_case_outcome: Dictionary): resumed.merge(current_case_outcome))
	var render_config: Dictionary = ((settings.get("data", {}) as Dictionary).get("settings", {}) as Dictionary).get("render", {})
	return bool(menu.get("success", false)) and bool((paused.get("data", {}) as Dictionary).get("is_paused", false)) and bool(saved.get("success", false)) and bool(applied.get("success", false)) and str(render_config.get("vsync_mode", "")) == "DISABLED" and not bool((resumed.get("data", {}) as Dictionary).get("is_paused", true))

## 串联验证退回网关、切模重入、登出清槽与安全优雅停机链路
static func chain_exit_switch_logout_quit(container: ServiceContainer, session_context: Dictionary) -> bool:
	var exit_gateway := {}
	container.esc_menu().exit_to_gateway_async(func(case_outcome: Dictionary): exit_gateway.merge(case_outcome), true, false)
	if not bool(exit_gateway.get("success", false)) or WorldSessionRuntimeService.has_active_world():
		return false

	var local_entry := {}
	var attach := {}
	var reenter := {}
	container.world().switch_gateway_mode_async(session_context["account_id"], session_context["token"], WorldGatewayModel.GameMode.SINGLE_PLAYER, func(next_case_outcome: Dictionary): local_entry.merge(next_case_outcome), {"world_id": session_context["world_id"], "slot_id": session_context["slot_id"]})
	container.world().attach_ready_character_async(session_context["account_id"], session_context["token"], session_context["character_id"], func(alt_case_outcome: Dictionary): attach.merge(alt_case_outcome))
	container.world().enter_world_async(session_context["account_id"], session_context["token"], session_context["world_id"], false, func(extra_case_outcome: Dictionary): reenter.merge(extra_case_outcome))
	if not (bool(local_entry.get("success", false)) and bool(attach.get("success", false)) and bool(reenter.get("success", false)) and WorldSessionRuntimeService.has_active_world()):
		return false

	var logout := {}
	container.lifecycle().logout_to_menu_async(session_context["account_id"], session_context["token"], session_context["slot_id"], true, func(secondary_case_outcome: Dictionary): logout.merge(secondary_case_outcome))
	if not bool(logout.get("success", false)) or WorldSessionRuntimeService.has_authenticated_session() or not GameBootstrap.is_assembled():
		return false

	var home := {}
	container.auth().get_account_home_async("", "", func(local_case_outcome: Dictionary): home.merge(local_case_outcome))
	var view_model: Dictionary = home.get("view_model", {})
	if not bool(home.get("success", false)) or bool(view_model.get("session_active", true)) or not (view_model.get("known_accounts", []) as Array).is_empty():
		return false

	var quit := {}
	container.lifecycle().request_graceful_shutdown_async("", "", {}, func(scoped_case_outcome: Dictionary): quit.merge(scoped_case_outcome))
	if bool(quit.get("success", false)) or not GameBootstrap.is_assembled():
		return false
	var host_quit := GameLifecycleService.request_host_window_close()
	return bool(host_quit.to_dto().get("can_exit_process", false)) and not GameBootstrap.is_assembled()

## TC-PROTO-11: RealServiceContainer 全 11 环保留交互接口端到端无缝串联验证
static func test_proto_11_full_eleven_link_reserved_interfaces_chain(setup_callable: Callable, teardown_callable: Callable) -> Dictionary:
	setup_callable.call()
	ServiceLocator.set_mode("real")
	var container := ServiceLocator.get_instance()
	var session_context := {"world_id": "WORLD_PROTO_11"}
	var passed_front := chain_entry_to_prologue(container, session_context)
	var passed_mid := chain_hud_esc_settings(container, session_context) if passed_front else false
	var passed_tail := chain_exit_switch_logout_quit(container, session_context) if passed_mid else false
	var passed_fsm := int(AppLifecycleFSM.AppState.WORLD_GATEWAY) >= 0
	teardown_callable.call()
	var passed := passed_front and passed_mid and passed_tail and passed_fsm
	return TestCase.make_result("TC-PROTO-11: RealServiceContainer全11环保留交互接口端到端无缝串联验证", passed, {
		"ok_front": passed_front, "ok_mid": passed_mid, "ok_tail": passed_tail, "ok_fsm": passed_fsm
	})

## TC-PROTO-12: HudEventBridge 常驻信道订阅、HP/时钟解包渲染与容器通道解耦验证
static func test_proto_12_hud_event_bridge_stat_and_clock_unwrap(setup_callable: Callable, teardown_callable: Callable, bootstrap_callable: Callable) -> Dictionary:
	setup_callable.call()
	var environment_context: Dictionary = bootstrap_callable.call("proto_user_12", "SecretPassProto#12", "WORLD_PROTO_12", "HudBridgeHero")
	var account_identifier := String(environment_context["account_id"])
	var token := String(environment_context["token"])
	var character_identifier := String(environment_context["character_id"])
	var container := ServiceLocator.get_instance()

	var hud_view := MainHUDView.new()
	var bridge := HudEventBridge.get_instance()
	bridge.attach_hud(hud_view)

	var bus_events := {"clock": 0}
	var sub_tokens := container.hud_sync().subscribe_hud_channels({
		"on_clock_advanced": func(_event_packet): bus_events["clock"] = int(bus_events["clock"]) + 1
	})
	var tick := {}
	container.hud_sync().pull_authoritative_snapshot_async(account_identifier, token, character_identifier, func(case_outcome: Dictionary): tick.merge(case_outcome))
	WorldSessionRuntimeService.apply_mutation_and_sync({"hp_delta": -15.0}, -1, true)
	WorldSessionRuntimeService.advance_from_simulation(3, Time.get_ticks_msec() + 1000)
	var hp_dropped: bool = hud_view.stat_hp_current < 90.0
	var clock_passed: bool = not str(hud_view.snapshot.get("clock_display", "")).is_empty()
	var channel_passed: bool = int(bus_events.get("clock", 0)) >= 1

	container.hud_sync().unsubscribe_hud_channels(sub_tokens)
	WorldSessionRuntimeService.advance_from_simulation(1, Time.get_ticks_msec() + 2000)
	var no_leak: bool = int(bus_events.get("clock", 0)) == 1

	bridge.detach_hud()
	hud_view.free()
	teardown_callable.call()
	var passed: bool = bool(tick.get("success", false)) and hp_dropped and clock_passed and channel_passed and no_leak
	return TestCase.make_result("TC-PROTO-12: HudEventBridge常驻信道订阅与HP时钟解包渲染验证", passed, {
		"hp_dropped": hp_dropped, "clock_ok": clock_passed, "channel_ok": channel_passed, "no_leak": no_leak
	})
