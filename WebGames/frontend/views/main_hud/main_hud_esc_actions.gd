# ==============================================================================
# 模块归属: 前端主界面视图域 (fe02 主界面 HUD · ESC 动作与会话上下文委托)
# 文件路径: res://frontend/views/main_hud/main_hud_esc_actions.gd
# 架构定位: BaseScreen ESC 菜单动作子控制器；承接暂停弹窗、存档、恢复、登出与退出网关流程
# 依赖与触发: 依赖 MainHUDView、MainHUDSubpanels、KEscMenuModal、ServiceLocator 与 NavManager
# 职责说明: 协调 ESC 模态框打开/动作分发、快捷设置同步、会话上下文解析与安全退场
# 退出语义与设计依据: 随 MainHUDSubpanels 清理；退出网关与停机统一经 IEscMenuService / ILifecycleService 收口
# ==============================================================================
## 主界面 HUD 的 ESC 菜单动作与会话上下文辅助控制器。
class_name MainHudEscActions
extends BaseScreen

const KEscMenuModalClass = preload("res://frontend/presentation/modals/k_esc_menu_modal.gd")

var _subpanels: MainHUDSubpanels = null
var _view: MainHUDView = null

## 绑定宿主子面板与主界面 HUD 视图引用。
func setup(subpanels: MainHUDSubpanels, host_view: MainHUDView) -> void:
	_subpanels = subpanels
	_view = host_view

## 释放持有的视图与子面板引用。
func cleanup() -> void:
	_subpanels = null
	_view = null

func _append_log(category: String, text: String) -> void:
	if _subpanels != null and is_instance_valid(_subpanels):
		_subpanels.append_battle_log(category, text)

## 解析当前活跃会话上下文（优先采用宿主视图上的账号与令牌）。
func resolve_session_context() -> Dictionary:
	var nav_context := NavManager.get_instance().get_active_session_context()
	if _view != null and is_instance_valid(_view):
		if not _view.current_account_id.is_empty():
			nav_context["account_id"] = _view.current_account_id
		if not _view.current_session_token.is_empty():
			nav_context["token"] = _view.current_session_token
	return nav_context

## 切换 ESC 主菜单面板可见性并同步打开权威 ESC 暂停模态框（兼容旧面板可见性属性）。
func toggle_main_menu() -> void:
	if _view == null or not is_instance_valid(_view):
		return
	_view.main_menu_visible = not _view.main_menu_visible
	_view._main_menu_panel.visible = _view.main_menu_visible
	if _view.main_menu_visible:
		_append_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.menu_opened"))
		if ModalManager.get_instance().has_bound_layer():
			open_esc_menu_modal()
	else:
		_append_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.menu_closed"))

## 打开后端驱动的 KEscMenuModal 暂停弹窗，并同步拉取菜单就绪态与当前状态。
func open_esc_menu_modal() -> KEscMenuModal:
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	var lifecycle_service: ILifecycleService = ServiceLocator.get_instance().lifecycle()
	var context_map: Dictionary = resolve_session_context()
	var modal := KEscMenuModalClass.new()
	if esc_service != null:
		esc_service.query_readiness_async(func(_readiness_reply: Dictionary) -> void:
			pass
		)
		esc_service.get_menu_state_async(func(state_reply: Dictionary) -> void:
			if is_instance_valid(modal):
				var payload: Dictionary = state_reply.get("data", state_reply) as Dictionary
				modal.apply_snapshot(payload)
		)
		esc_service.pause_game_async(func(_pause_reply: Dictionary) -> void:
			pass
		)
	if lifecycle_service != null:
		lifecycle_service.pause_game_async(
			str(context_map.get("account_id", "")),
			str(context_map.get("token", "")),
			"ESC_MENU"
		)
	modal.esc_action_requested.connect(_on_esc_modal_action_requested.bind(modal))
	if ModalManager.get_instance().has_bound_layer():
		ModalManager.get_instance().open_modal(modal, false)
	return modal

func _on_esc_modal_action_requested(action_name: String, modal: KEscMenuModal) -> void:
	if action_name == "save":
		_handle_esc_save_action()
		return
	if ModalManager.get_instance().has_bound_layer():
		ModalManager.get_instance().close_modal(modal)
	if action_name == "resume":
		_handle_esc_resume_action()
		return
	if action_name == "settings":
		if _subpanels != null and is_instance_valid(_subpanels):
			_subpanels.on_menu_settings_pressed()
		return
	var route_callables: Dictionary = {
		"exit_gateway": Callable(self, "on_menu_exit_to_gateway_pressed"),
		"logout_account": Callable(self, "on_menu_logout_to_account_home_pressed"),
		"quit_game": Callable(self, "on_menu_quit_game_pressed")
	}
	if route_callables.has(action_name):
		(route_callables[action_name] as Callable).call()

func _handle_esc_save_action() -> void:
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	if esc_service == null:
		return
	var context_map: Dictionary = resolve_session_context()
	var target_slot: String = str(context_map.get("slot_id", "SLOT_01"))
	esc_service.request_save_async(target_slot, true, func(save_reply: Dictionary) -> void:
		var toast_key := "ui.fe02.battle_log.save_ok" if bool(save_reply.get("success", false)) else "ERR_SAVE_FAILED"
		NavManager.get_instance().show_toast(toast_key, NavTypes.ToastLevel.INFO)
	)

func _handle_esc_resume_action() -> void:
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	var lifecycle_service: ILifecycleService = ServiceLocator.get_instance().lifecycle()
	var context_map: Dictionary = resolve_session_context()
	if esc_service != null:
		esc_service.resume_game_async(func(_reply: Dictionary) -> void:
			pass
		)
	if lifecycle_service != null:
		lifecycle_service.resume_game_async(str(context_map.get("account_id", "")), str(context_map.get("token", "")))
	if _view != null and is_instance_valid(_view):
		_view.main_menu_visible = false
		if _view._main_menu_panel != null:
			_view._main_menu_panel.visible = false

## 经 ESC 服务提交快捷画质/性能设置补丁。
func apply_esc_quick_settings(settings_patch: Dictionary) -> void:
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	if esc_service == null:
		return
	esc_service.apply_settings_async(settings_patch, func(_reply: Dictionary) -> void:
		pass
	)

## 经 ILifecycleService 安全登出当前账号并返回账号首页。
func on_menu_logout_to_account_home_pressed() -> void:
	var context_map: Dictionary = resolve_session_context()
	var lifecycle_service: ILifecycleService = ServiceLocator.get_instance().lifecycle()
	if lifecycle_service == null:
		NavManager.get_instance().pop_to_root("account_home")
		return
	lifecycle_service.logout_to_menu_async(
		str(context_map.get("account_id", "")),
		str(context_map.get("token", "")),
		str(context_map.get("slot_id", "SLOT_01")),
		true,
		func(_reply: Dictionary) -> void:
			HudEventBridge.get_instance().detach_hud()
			AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.MAIN_MENU)
			NavManager.get_instance().pop_to_root("account_home")
	)

## 弹出退出选择对话框（返回账号网关或退出游戏）。
func on_menu_exit_pressed() -> void:
	_append_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.exit_game"))
	var title := UIIntermediary.text("ui.fe02.menu.exit_dialog_title")
	var dialog_message := UIIntermediary.text("ui.fe02.menu.exit_dialog_msg")
	DialogManager.get_instance().show_exit_choice(
		title, dialog_message,
		Callable(self, "on_menu_exit_to_gateway_pressed"),
		Callable(self, "on_menu_quit_game_pressed")
	)

## 执行退回世界网关：经 IEscMenuService 异步保存/归档后，仅当成功时解绑 HUD 并切换页面。
func on_menu_exit_to_gateway_pressed(_gateway: RefCounted = null) -> void:
	_append_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.exiting_to_archive"))
	var account_id: String = _view.current_account_id if _view != null and is_instance_valid(_view) else ""
	var session_token: String = _view.current_session_token if _view != null and is_instance_valid(_view) else ""
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	if esc_service == null:
		NavManager.get_instance().show_toast("ERR_SERVICE_UNAVAILABLE", NavTypes.ToastLevel.ERROR)
		return
	esc_service.exit_to_gateway_async(
		func(reply_payload: Dictionary) -> void:
			if bool(reply_payload.get("success", false)):
				HudEventBridge.get_instance().detach_hud()
				NavManager.get_instance().pop_to_root("world_gateway", {
					"account_id": account_id,
					"token": session_token
				})
			else:
				var error_message := str(reply_payload.get("message", reply_payload.get("error_code", "ERR_EXIT_GATEWAY_FAILED")))
				NavManager.get_instance().show_toast(error_message, NavTypes.ToastLevel.ERROR),
		true,
		false
	)

## 执行保存并退出游戏：经 IEscMenuService 提交停机请求，仅成功且非无头环境时退出场景树。
func on_menu_quit_game_pressed() -> void:
	_append_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.saving_and_quitting"))
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	if esc_service == null:
		NavManager.get_instance().show_toast("ERR_SERVICE_UNAVAILABLE", NavTypes.ToastLevel.ERROR)
		return
	esc_service.quit_game_async(
		func(reply_payload: Dictionary) -> void:
			if bool(reply_payload.get("success", false)):
				HudEventBridge.get_instance().detach_hud()
				if _view != null and is_instance_valid(_view) and _view.get_tree() != null and DisplayServer.get_name() != "headless":
					_view.get_tree().quit()
			else:
				var error_message := str(reply_payload.get("message", reply_payload.get("error_code", "ERR_QUIT_GAME_FAILED")))
				NavManager.get_instance().show_toast(error_message, NavTypes.ToastLevel.ERROR),
		true,
		false,
		false
	)
