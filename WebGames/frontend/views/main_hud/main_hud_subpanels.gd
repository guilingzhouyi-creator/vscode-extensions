# ==============================================================================
# 模块归属: 前端主界面视图域 (fe02 主界面 HUD 子面板委托)
# 文件路径: res://frontend/views/main_hud/main_hud_subpanels.gd
# 架构定位: BaseScreen 附属子面板控制器；管理小地图、动作条、任务追踪、主菜单与战报
# 依赖与触发: 依赖 MainHUDView、UIIntermediary、ThemeManager、NavManager 与 HudEventBridge
# 职责说明: 初始化 HUD 静态文案、绑定动作栏与菜单信号、更新状态条并派发退出请求
# 退出语义与设计依据: 随 MainHUDView 生命周期清理；退回网关或退出游戏派发统一请求信封
# ==============================================================================
## 主界面 HUD 子面板委托控制器，负责小地图、动作栏、任务追踪与 ESC 菜单逻辑。
class_name MainHUDSubpanels
extends BaseScreen

const KBadgeClass = preload("res://frontend/components/k_badge.gd")
const KCurrencyBarClass = preload("res://frontend/components/k_currency_bar.gd")
const KStatusBarClass = preload("res://frontend/components/k_status_bar.gd")
const KEscMenuModalClass = preload("res://frontend/presentation/modals/k_esc_menu_modal.gd")
const QuickInventoryDrawerClass = preload("res://frontend/views/main_hud/quick_inventory_drawer.gd")

var currency_bar: KCurrencyBar = null
var health_status_bar: KStatusBar = null
var _view: MainHUDView = null
var _quick_inventory_drawer: QuickInventoryDrawer = null

func _exit_tree() -> void:
	if _quick_inventory_drawer != null and is_instance_valid(_quick_inventory_drawer) and not _quick_inventory_drawer.is_inside_tree():
		_quick_inventory_drawer.queue_free()
	_quick_inventory_drawer = null

## 绑定宿主主界面 HUD 视图实例。
func setup(host_view: MainHUDView) -> void:
	_view = host_view

## 创建或复用货币栏组件。
func create_currency_bar() -> KCurrencyBar:
	currency_bar = _ensure_currency_bar(currency_bar, KCurrencyBarClass, true, true) as KCurrencyBar
	return currency_bar

## 创建或复用生命值状态条组件。
func create_status_bar(label_key: String = "") -> KStatusBar:
	health_status_bar = _ensure_status_bar(health_status_bar, KStatusBarClass, label_key) as KStatusBar
	return health_status_bar

## 刷新顶栏生命值、法力值与行动力进度条数值。
func refresh_status_bars(
	health_points: float,
	health_points_max: float,
	mana_points: float,
	mana_points_max: float,
	action_points: float,
	action_points_max: float,
) -> void:
	if _view == null:
		return
	KStatusBarClass.refresh_bar(_view.health_bar, null, health_points, health_points_max)
	KStatusBarClass.refresh_bar(_view.mana_bar, null, mana_points, mana_points_max)
	KStatusBarClass.refresh_bar(_view.action_points_bar, null, action_points, action_points_max)

# ==============================================================================
# 静态文案初始化
# ==============================================================================

## 初始化小地图、战报栏、任务追踪与 ESC 主菜单静态文案。
func init_subpanels_text() -> void:
	if _view == null:
		return
	if _view.has_node("MiniMapPanel/VBox/MiniMapTitle"):
		UIIntermediary.resolve(_view.get_node("MiniMapPanel/VBox/MiniMapTitle"), "ui.fe02.minimap.title")
	if _view.has_node("BattleLogPanel/VBox/BattleLogTitle"):
		UIIntermediary.resolve(_view.get_node("BattleLogPanel/VBox/BattleLogTitle"), "ui.fe02.battle_log.title")
	UIIntermediary.resolve(_view.quest_title_label, "ui.fe02.quest.title")
	if _view.has_node("MainMenuPanel/VBox/MenuTitle"):
		UIIntermediary.resolve(_view.get_node("MainMenuPanel/VBox/MenuTitle"), "ui.fe02.menu.title")

	var menu_bindings: Array = [
		[_view.menu_character_button, "ui.fe02.menu.character"],
		[_view.menu_inventory_button, "ui.fe02.menu.inventory"],
		[_view.menu_skills_button, "ui.fe02.menu.skills"],
		[_view.menu_map_button, "ui.fe02.menu.map"],
		[_view.menu_quests_button, "ui.fe02.menu.quests"],
		[_view.menu_mail_button, "ui.fe02.menu.mail"],
		[_view.menu_settings_button, "ui.fe02.menu.settings"],
		[_view.menu_exit_button, "ui.fe02.menu.exit"]
	]
	for binding_entry in menu_bindings:
		UIIntermediary.resolve(binding_entry[0], str(binding_entry[1]))

# ==============================================================================
# 信号绑定
# ==============================================================================

## 绑定小地图缩放、快捷动作栏槽位与 ESC 主菜单按钮信号。
func connect_signals() -> void:
	if _view == null:
		return
	connect_managed(_view.minimap_zoom_in_button.pressed, on_minimap_zoom_in_pressed)
	connect_managed(_view.minimap_zoom_out_button.pressed, on_minimap_zoom_out_pressed)

	for button_index in _view.action_slot_buttons.size():
		var slot_button: Button = _view.action_slot_buttons[button_index]
		var slot_index: int = button_index + 1
		connect_managed(slot_button.pressed, func(): on_action_slot_pressed(slot_index))

	connect_managed(_view.menu_character_button.pressed, on_menu_character_pressed)
	connect_managed(_view.menu_inventory_button.pressed, on_menu_inventory_pressed)
	connect_managed(_view.menu_skills_button.pressed, on_menu_skills_pressed)
	connect_managed(_view.menu_map_button.pressed, on_menu_map_pressed)
	connect_managed(_view.menu_quests_button.pressed, on_menu_quests_pressed)
	connect_managed(_view.menu_mail_button.pressed, on_menu_mail_pressed)
	connect_managed(_view.menu_settings_button.pressed, on_menu_settings_pressed)
	connect_managed(_view.menu_exit_button.pressed, on_menu_exit_pressed)

# ==============================================================================
# 小地图
# ==============================================================================

## 刷新小地图坐标与当前缩放倍率展示。
func refresh_minimap_coords() -> void:
	if _view and _view.minimap_coordinates_label:
		UIIntermediary.resolve(_view.minimap_coordinates_label, "ui.fe02.minimap.coords", {
			"x": _view.minimap_coords.x, "y": _view.minimap_coords.y, "zoom": "%.1f" % _view.minimap_zoom
		})

## 放大地图缩放比例并刷新坐标显示。
func on_minimap_zoom_in_pressed() -> void:
	if _view == null:
		return
	_view.minimap_zoom = minf(_view.minimap_zoom + 0.25, MainHUDView.MINIMAP_MAX_ZOOM)
	refresh_minimap_coords()

## 缩小地图缩放比例并刷新坐标显示。
func on_minimap_zoom_out_pressed() -> void:
	if _view == null:
		return
	_view.minimap_zoom = maxf(_view.minimap_zoom - 0.25, MainHUDView.MINIMAP_MIN_ZOOM)
	refresh_minimap_coords()

# ==============================================================================
# 快捷动作栏
# ==============================================================================

## 补齐 8 个默认动作槽位并刷新界面展示。
func init_action_bar() -> void:
	if _view == null:
		return
	while _view.action_bar_slots.size() < 8:
		_view.action_bar_slots.append({
			"slot": _view.action_bar_slots.size() + 1,
			"skill_id": "",
			"cd_remain": 0.0,
			"icon": "res://icon.svg"
		})
	refresh_action_bar()

## 根据槽位技能与冷却状态更新动作栏按钮文字与提示。
func refresh_action_bar() -> void:
	if _view == null:
		return
	for slot_index in _view.action_slot_buttons.size():
		var slot_button: Button = _view.action_slot_buttons[slot_index]
		var slot_entry: Dictionary = _view.action_bar_slots[slot_index]
		var skill_id: String = str(slot_entry.get("skill_id", ""))
		var cooldown_remaining: float = float(slot_entry.get("cd_remain", 0.0))
		if skill_id.is_empty():
			slot_button.text = "%d" % (slot_index + 1)
		else:
			var skill_name := UIIntermediary.text("ui.fe02.skill." + skill_id)
			slot_button.text = "%d\n%s" % [slot_index + 1, skill_name]
		slot_button.disabled = cooldown_remaining > 0.0
		if cooldown_remaining > 0.0:
			slot_button.tooltip_text = UIIntermediary.text("ui.fe02.action_bar.cooling", {"seconds": "%.1f" % cooldown_remaining})
		else:
			slot_button.tooltip_text = UIIntermediary.text("ui.fe02.action_bar.hotkey", {"key": slot_index + 1})

## 触发动作槽位点击并向战报终端写入成功或失败日志。
func on_action_slot_pressed(slot_index: int) -> void:
	if _view == null:
		return
	if not _view.try_consume_action_cooldown("hud_slot_%d" % slot_index, int(DesignTokens.DEBOUNCE_DELAY * 1000.0)):
		return
	var trigger_result := _view.trigger_action_slot(slot_index)
	if bool(trigger_result.get("success", false)):
		var skill_name := UIIntermediary.text("ui.fe02.skill." + str(trigger_result.get("skill_id", "")))
		append_battle_log("SKILL", UIIntermediary.text("ui.fe02.battle_log.skill_cast", {"skill": skill_name, "slot": slot_index}))
	else:
		append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.skill_cast_fail", {"reason": str(trigger_result.get("reason", ""))}))

# ==============================================================================
# 战报日志终端
# ==============================================================================

## 按分类着色并向战报终端追加一条格式化日志。
func append_battle_log(category: String, text: String) -> void:
	if _view == null or _view.battle_log_rich_text == null:
		return
	var theme_manager := ThemeManager.get_instance()
	var color_tag := theme_manager.get_bbcode_color_tag(category)
	_view.battle_log_rich_text.append_text("%s[%s] %s[/color]\n" % [color_tag, category, text])

# ==============================================================================
# 任务追踪栏
# ==============================================================================

## 刷新主线、支线与日常三条任务追踪条目展示。
func refresh_quest_tracker() -> void:
	if _view == null:
		return
	var quest_slots := [_view.quest_entry_1, _view.quest_entry_2, _view.quest_entry_3]
	if not _view.hud_quests.is_empty():
		for slot_index in range(quest_slots.size()):
			var slot_container: VBoxContainer = quest_slots[slot_index]
			if slot_container == null:
				continue
			if slot_index < _view.hud_quests.size() and _view.hud_quests[slot_index] is Dictionary:
				var quest_map := _view.hud_quests[slot_index] as Dictionary
				slot_container.visible = true
				set_quest_entry(
					slot_container,
					str(quest_map.get("title", "ui.fe02.quest.title")),
					str(quest_map.get("desc", "")),
					float(quest_map.get("progress", 0.0))
				)
			else:
				slot_container.visible = false
		return
	for slot_container in quest_slots:
		if slot_container != null:
			slot_container.visible = false

## 更新单个任务追踪条目的标题、描述及进度条。
func set_quest_entry(quest_entry: VBoxContainer, title_key: String, description_key: String, progress: float) -> void:
	if not quest_entry:
		return
	if quest_entry.get_child_count() >= 1 and quest_entry.get_child(0) is Label:
		UIIntermediary.resolve(quest_entry.get_child(0), title_key)
	if quest_entry.get_child_count() >= 2 and quest_entry.get_child(1) is Label:
		UIIntermediary.resolve(quest_entry.get_child(1), description_key)
	if quest_entry.get_child_count() >= 3 and quest_entry.get_child(2) is ProgressBar:
		var progress_bar: ProgressBar = quest_entry.get_child(2)
		KStatusBarClass.refresh_bar(progress_bar, null, progress * 100.0, 100.0)

# ==============================================================================
# 主菜单（ESC 呼出与导航）
# ==============================================================================

## 切换 ESC 主菜单面板可见性并同步打开权威 ESC 暂停模态框（兼容旧面板可见性属性）。
func toggle_main_menu() -> void:
	if _view == null:
		return
	_view.main_menu_visible = not _view.main_menu_visible
	_view._main_menu_panel.visible = _view.main_menu_visible
	if _view.main_menu_visible:
		append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.menu_opened"))
		if ModalManager.get_instance().has_bound_layer():
			open_esc_menu_modal()
	else:
		append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.menu_closed"))

## 打开后端驱动的 KEscMenuModal 暂停弹窗，并同步拉取菜单就绪态与当前状态
func open_esc_menu_modal() -> KEscMenuModal:
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	var lifecycle_service: ILifecycleService = ServiceLocator.get_instance().lifecycle()
	var context_map: Dictionary = _resolve_session_context()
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
	var route_callables: Dictionary = {
		"settings": Callable(self, "on_menu_settings_pressed"),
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
	var context_map: Dictionary = _resolve_session_context()
	var target_slot: String = str(context_map.get("slot_id", "SLOT_01"))
	esc_service.request_save_async(target_slot, true, func(save_reply: Dictionary) -> void:
		var toast_key := "ui.fe02.battle_log.save_ok" if bool(save_reply.get("success", false)) else "ERR_SAVE_FAILED"
		NavManager.get_instance().show_toast(toast_key, NavTypes.ToastLevel.INFO)
	)

func _handle_esc_resume_action() -> void:
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	var lifecycle_service: ILifecycleService = ServiceLocator.get_instance().lifecycle()
	var context_map: Dictionary = _resolve_session_context()
	if esc_service != null:
		esc_service.resume_game_async(func(_reply: Dictionary) -> void:
			pass
		)
	if lifecycle_service != null:
		lifecycle_service.resume_game_async(str(context_map.get("account_id", "")), str(context_map.get("token", "")))
	if _view != null:
		_view.main_menu_visible = false
		if _view._main_menu_panel != null:
			_view._main_menu_panel.visible = false

## 同步拉取常驻 HUD 权威快照至主界面显示
func sync_resident_hud_state() -> void:
	var hud_sync_service: IHudSyncService = ServiceLocator.get_instance().hud_sync()
	if hud_sync_service == null:
		return
	var context_map: Dictionary = _resolve_session_context()
	hud_sync_service.pull_authoritative_snapshot_async(
		str(context_map.get("account_id", "")),
		str(context_map.get("token", "")),
		str(context_map.get("character_id", "")),
		func(sync_reply: Dictionary) -> void:
			if _view != null and is_instance_valid(_view) and bool(sync_reply.get("success", false)):
				var data_map: Dictionary = sync_reply.get("data", sync_reply) as Dictionary
				var hud_snapshot: Dictionary = data_map.get("hud_snapshot", data_map) as Dictionary
				_view.apply_snapshot(hud_snapshot)
	)

## 向后端推进世界历法时钟并接收权威回包刷新视图
func advance_world_clock_tick(clock_hours_delta: int = 1) -> void:
	var hud_sync_service: IHudSyncService = ServiceLocator.get_instance().hud_sync()
	if hud_sync_service == null:
		return
	var context_map: Dictionary = _resolve_session_context()
	hud_sync_service.tick_world_clock_async(
		str(context_map.get("account_id", "")),
		str(context_map.get("token", "")),
		str(context_map.get("character_id", "")),
		{"clock_hours_delta": clock_hours_delta},
		func(tick_reply: Dictionary) -> void:
			if _view != null and is_instance_valid(_view) and bool(tick_reply.get("success", false)):
				var data_map: Dictionary = tick_reply.get("data", tick_reply) as Dictionary
				if data_map.has("hud_snapshot"):
					_view.apply_snapshot(data_map.get("hud_snapshot", {}) as Dictionary)
	)

## 经 ESC 服务提交快捷画质/性能设置补丁
func apply_esc_quick_settings(settings_patch: Dictionary) -> void:
	var esc_service: IEscMenuService = ServiceLocator.get_instance().esc_menu()
	if esc_service == null:
		return
	esc_service.apply_settings_async(settings_patch, func(_reply: Dictionary) -> void:
		pass
	)

## 经 ILifecycleService 安全登出当前账号并返回账号首页
func on_menu_logout_to_account_home_pressed() -> void:
	var context_map: Dictionary = _resolve_session_context()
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

## 在右侧抽屉打开快捷装备与背包面板
func open_quick_inventory_drawer() -> QuickInventoryDrawer:
	if _quick_inventory_drawer == null or not is_instance_valid(_quick_inventory_drawer):
		_quick_inventory_drawer = QuickInventoryDrawerClass.new()
	DrawerManager.get_instance().open_drawer(_quick_inventory_drawer, DrawerManager.EdgeSide.RIGHT)
	_quick_inventory_drawer.refresh_from_backend()
	return _quick_inventory_drawer

## 打开配置驱动的新手操作指引覆层并写入战报日志
func open_tutorial_overlay() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.tutorial.title"))
	NavManager.get_instance().start_tutorial()

## 统一功能页导航分发器，补全全站各功能屏幕从主界面直达入口
func open_feature_screen(target_screen_id: String, additional_parameters: Dictionary = {}) -> Control:
	var combined_parameters := _resolve_session_context()
	combined_parameters.merge(additional_parameters, true)
	return NavManager.get_instance().push_screen(target_screen_id, combined_parameters)

## 快捷打开战斗页
func open_combat_view() -> Control: return open_feature_screen("combat_view")
## 快捷打开祈愿抽卡页
func open_gacha_wish() -> Control: return open_feature_screen("gacha_wish")
## 快捷打开公会社交页
func open_guild_social() -> Control: return open_feature_screen("guild_social")
## 快捷打开经济交易行页
func open_economy_trade() -> Control: return open_feature_screen("economy_trade")
## 快捷打开怪物生态图鉴页
func open_monster_ecology() -> Control: return open_feature_screen("monster_ecology")
## 快捷打开公告通知页
func open_notification_bulletin() -> Control: return open_feature_screen("notification_bulletin")
## 快捷打开系统存档回放页
func open_system_save() -> Control: return open_feature_screen("system_save")
## 快捷打开工具与改名页
func open_misc_edge() -> Control: return open_feature_screen("misc_edge")
## 快捷打开百科全书图鉴页
func open_codex_encyclopedia() -> Control: return open_feature_screen("codex_encyclopedia")
## 快捷打开联机大厅页
func open_multiplayer_lobby() -> Control: return open_feature_screen("multiplayer_lobby")

func _resolve_session_context() -> Dictionary:
	var nav_context := NavManager.get_instance().get_active_session_context()
	if _view != null:
		if not _view.current_account_id.is_empty():
			nav_context["account_id"] = _view.current_account_id
		if not _view.current_session_token.is_empty():
			nav_context["token"] = _view.current_session_token
	return nav_context

## 向邮件菜单按钮右上角挂载层级红点徽章。
func attach_mail_red_dot_badge() -> void:
	if _view == null or _view.menu_mail_button == null:
		return
	var badge := KBadgeClass.new()
	badge.name = "MailRedDotBadge"
	badge.red_dot_path = "menu.mail"
	badge.custom_minimum_size = Vector2(DesignTokens.SPACING_MD, DesignTokens.SPACING_MD)
	badge.set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
	_view.menu_mail_button.add_child(badge)

## 导航打开角色成长界面。
func on_menu_character_pressed() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.open_character"))
	NavManager.get_instance().push_screen("character_progression")

## 导航打开生产工坊界面。
func on_menu_inventory_pressed() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.open_inventory"))
	NavManager.get_instance().push_screen("crafting_workshop")

## 导航打开魔法书编纂工坊界面。
func on_menu_skills_pressed() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.open_skills"))
	NavManager.get_instance().push_screen("grimoire_authoring")

## 导航打开世界地图界面。
func on_menu_map_pressed() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.open_map"))
	NavManager.get_instance().push_screen("world_map")

## 导航打开任务因果链界面。
func on_menu_quests_pressed() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.open_quests"))
	NavManager.get_instance().push_screen("quest_causality")

## 导航打开邮件系统界面。
func on_menu_mail_pressed() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.open_mail"))
	NavManager.get_instance().push_screen("mail_system")

## 导航打开设置中心界面。
func on_menu_settings_pressed() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.open_settings"))
	NavManager.get_instance().push_screen("settings_center")

## 弹出退出选择对话框（返回账号网关或退出游戏）。
func on_menu_exit_pressed() -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.exit_game"))
	var title := UIIntermediary.text("ui.fe02.menu.exit_dialog_title")
	var dialog_message := UIIntermediary.text("ui.fe02.menu.exit_dialog_msg")
	DialogManager.get_instance().show_exit_choice(
		title, dialog_message,
		Callable(self, "on_menu_exit_to_gateway_pressed"),
		Callable(self, "on_menu_quit_game_pressed")
	)

## 执行退回世界网关：经 IEscMenuService 异步保存/归档后，仅当成功时解绑 HUD 并切换页面。
func on_menu_exit_to_gateway_pressed(_gateway: RefCounted = null) -> void:
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.exiting_to_archive"))
	var account_id: String = _view.current_account_id if _view != null else ""
	var session_token: String = _view.current_session_token if _view != null else ""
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
	append_battle_log("SYSTEM", UIIntermediary.text("ui.fe02.battle_log.saving_and_quitting"))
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

# ==============================================================================
# 补全面板 UI 辅助
# ==============================================================================

## 刷新命令补全面板可见性、候选命令条目与页码提示。
func refresh_completion_panel() -> void:
	if _view == null or not _view._completion_panel or not _view.completion_rich_text_label:
		return
	_view._completion_panel.visible = _view.completion_visible
	if not _view.completion_visible:
		return
	_view.completion_rich_text_label.clear()
	if _view.completion_entries.is_empty():
		_view.completion_rich_text_label.append_text(UIIntermediary.text("ui.fe02.chat.completion_no_match"))
	else:
		var theme_manager := ThemeManager.get_instance()
		var color_tag := theme_manager.get_bbcode_color_tag("SYSTEM")
		for entry in _view.completion_entries:
			_view.completion_rich_text_label.append_text("%s/%s[/color]\n" % [color_tag, str(entry)])
	if _view.completion_page_label and _view.completion_total_pages > 0:
		UIIntermediary.resolve(_view.completion_page_label, "ui.fe02.chat.completion_page_hint", {
			"cur": _view.completion_page_index + 1, "total": _view.completion_total_pages
		})

## 同步命令补全页快照到主 HUD 视图状态（循环外浅拷贝分页条目）。
func apply_completion_page(page_result: Dictionary) -> void:
	if _view == null:
		return
	_view.completion_entries = page_result.entries.duplicate()
	_view.completion_page_index = page_result.page_index
	_view.completion_total_pages = page_result.total_pages

## 全量重绘聊天终端消息列表（初始化与频道切换时触发）。
func refresh_chat_view() -> void:
	if _view == null or not _view._chat_rich_text_label:
		return
	_view._chat_rich_text_label.clear()
	var theme_manager := ThemeManager.get_instance()
	for message_entry in _view.message_terminal_buffer:
		var tag: String = message_entry.get("tag", "SYSTEM")
		var text: String = message_entry.get("text", "")
		var color_tag := theme_manager.get_bbcode_color_tag(tag)
		_view._chat_rich_text_label.append_text("%s[%s] %s[/color]\n" % [color_tag, tag, text])
