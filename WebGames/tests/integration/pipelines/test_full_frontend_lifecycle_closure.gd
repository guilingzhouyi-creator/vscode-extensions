# ==============================================================================
# 模块归属: 集成测试体系 (Tests · Integration · Full Frontend Lifecycle Closure)
# 文件路径: res://tests/integration/pipelines/test_full_frontend_lifecycle_closure.gd
# 架构定位: End-to-End Frontend Lifecycle, New Screens & ESC/Drawer Integration Suite
# 依赖与触发: 上游: TestRegistry | 下游: AppBootstrap, NavManager, MainHUDSubpanels, 5 New Views
# 职责说明: 验证 AppBootstrap 全壳装配、5 大新增生命周期/玩法页面实场景挂载与 MainHUD 暂停弹窗/背包抽屉全链联动。
# 退出语义与设计依据: 真实场景树全链验证与孤立节点零增量退出契约
# ==============================================================================

## TestFullFrontendLifecycleClosure：全端生命周期视图路由、AppRoot 壳层覆盖物与 HUD 模态/抽屉集成套件
class_name TestFullFrontendLifecycleClosure
extends RefCounted

const FeMountHelper = preload("res://tests/unit/frontend/fe_mount_test_helper.gd")

## 执行全部全端生命周期全链集成用例并返回结果报告
static func run_all_tests() -> Dictionary:
	var case_results: Array[Dictionary] = []
	case_results.append(_test_app_bootstrap_mounts_overlays_and_routes())
	case_results.append(_test_mount_new_screens_real_mode())
	case_results.append(_test_main_hud_esc_modal_and_drawer_closure())

	var all_passed := true
	var passed_count := 0
	for case_entry in case_results:
		if bool(case_entry.get("passed", false)):
			passed_count += 1
		else:
			all_passed = false
	return {
		"domain": "full_frontend_lifecycle_closure",
		"total": case_results.size(),
		"passed": passed_count,
		"all_passed": all_passed,
		"results": case_results
	}

static func _reset_frontend_singletons() -> void:
	ModalManager.reset_instance()
	DrawerManager.reset_instance()
	FocusInputManager.reset_instance()
	UIAudioBridge.reset_instance()
	NavManager.reset_instance()
	AppBootstrap.reset_for_tests()
	AppLifecycleFSM.get_instance().reset()
	ServiceLocator.reset()
	WorldSessionRuntimeService.reset_for_tests()

static func _test_app_bootstrap_mounts_overlays_and_routes() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	_reset_frontend_singletons()

	var mount_handle := FeMountHelper.mount_scene("res://frontend/app/app_root.tscn", "real")
	var app_root := mount_handle.get("view", null) as AppRoot
	var nav := NavManager.get_instance()
	var routes := NavManager.get_reserved_chain_routes()

	var screens_registered: bool = nav.has_screen("app_error") \
		and nav.has_screen("account_home") \
		and nav.has_screen("result_settlement") \
		and nav.has_screen("multiplayer_lobby") \
		and nav.has_screen("codex_encyclopedia")

	var shell_nodes_ready: bool = app_root != null \
		and app_root.ui_audio_sink != null \
		and app_root.recovery_overlay != null \
		and app_root.tutorial_overlay != null \
		and app_root.debug_console != null \
		and str(routes.get("esc_menu", "")) == "res://frontend/presentation/modals/k_esc_menu_modal.gd"

	FeMountHelper.unmount_scene(mount_handle)
	_reset_frontend_singletons()
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FELC-01: AppBootstrap 全壳覆盖层装配与 27 屏路由就绪",
		"passed": bool(mount_handle.get("ok", false)) and screens_registered and shell_nodes_ready and (orphan_after <= orphan_before)
	}

static func _test_mount_new_screens_real_mode() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	_reset_frontend_singletons()
	var scene_paths: Array[String] = [
		"res://frontend/views/app_error/app_error_view.tscn",
		"res://frontend/views/account_home/account_home_view.tscn",
		"res://frontend/views/result_settlement/result_settlement_view.tscn",
		"res://frontend/views/multiplayer_lobby/multiplayer_lobby_view.tscn",
		"res://frontend/views/codex_encyclopedia/codex_encyclopedia_view.tscn",
	]
	var all_mounted := true
	for scene_path in scene_paths:
		var mount_handle := FeMountHelper.mount_scene(scene_path, "real")
		var mounted_view: Control = mount_handle.get("view", null) as Control
		var passed_one: bool = bool(mount_handle.get("ok", false)) and mounted_view != null and mounted_view is BaseScreen
		if mounted_view is ResultSettlementView:
			(mounted_view as ResultSettlementView).apply_snapshot({
				"outcome_type": ResultSettlementSnapshot.OUTCOME_VICTORY,
				"reward_gold": 250,
				"reward_experience": 120,
				"elapsed_seconds": 45
			})
		elif mounted_view is AppErrorView:
			(mounted_view as AppErrorView).apply_snapshot({"error_code": "ERR_NETWORK_TIMEOUT", "recoverable": true})
		elif mounted_view is CodexEncyclopediaView:
			(mounted_view as CodexEncyclopediaView).apply_snapshot({
				"entries": [{"id": "MON_SLIME", "name": "Slime", "category": "monster", "rarity": 1}]
			})
		FeMountHelper.unmount_scene(mount_handle)
		all_mounted = all_mounted and passed_one

	_reset_frontend_singletons()
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FELC-02: 5 类新增生命周期与玩法视图真场景挂载及零泄漏卸载",
		"passed": all_mounted and (orphan_after <= orphan_before)
	}

static func _test_main_hud_esc_modal_and_drawer_closure() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	_reset_frontend_singletons()
	var mount_handle := FeMountHelper.mount_scene("res://frontend/app/app_root.tscn", "real")
	var app_root := mount_handle.get("view", null) as AppRoot
	var is_passed := false
	if app_root != null:
		var hud_view := NavManager.get_instance().push_screen("main_hud", {"account_id": "PROBE_ACC", "token": "PROBE_TOK", "slot_id": "SLOT_01"}) as MainHUDView
		if hud_view != null:
			var subpanels: MainHUDSubpanels = hud_view._get_subpanels()
			subpanels.sync_resident_hud_state()
			subpanels.advance_world_clock_tick(1)
			var esc_actions := subpanels.get_esc_actions()
			var esc_actions_reused := subpanels.get_esc_actions()
			var esc_session := esc_actions.resolve_session_context()
			var esc_context_ok := esc_actions != null and esc_actions == esc_actions_reused \
				and str(esc_session.get("account_id", "")) == "PROBE_ACC" \
				and str(esc_session.get("token", "")) == "PROBE_TOK"
			var esc_modal := esc_actions.open_esc_menu_modal()
			var drawer := subpanels.open_quick_inventory_drawer()
			is_passed = esc_context_ok and (esc_modal != null) and ModalManager.get_instance().get_modal_count() >= 1 and (drawer != null) and DrawerManager.get_instance().is_drawer_open()
			DrawerManager.get_instance().close_drawer(drawer)
			ModalManager.get_instance().close_modal(esc_modal)
	FeMountHelper.unmount_scene(mount_handle)
	_reset_frontend_singletons()
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FELC-03: MainHUD 常驻同步、KEscMenuModal 与 QuickInventoryDrawer 联动全链验证",
		"passed": is_passed and (orphan_after <= orphan_before)
	}
