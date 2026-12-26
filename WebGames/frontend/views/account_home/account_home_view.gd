# ==============================================================================
# 模块归属: 前端账号首页视图域 (Frontend · AccountHomeView · LINK_10)
# 文件路径: res://frontend/views/account_home/account_home_view.gd
# 架构定位: BaseScreen 视图控制器；承接 AppLifecycleFSM.MAIN_MENU 与账号总览路由
# 依赖与触发: 上游: NavManager | 下游: ServiceLocator.auth()/lifecycle(), AccountHomeSnapshot,
# KCharacterCard, KPageHeader
# 职责说明: 调用后端 GET_ACCOUNT_HOME_VIEW_MODEL 与 LOGIN_GUEST，纯呈现活跃账号、最近档案与安全登出入口。
# 退出语义与设计依据: 表现层零凭据篡改与单向快照注入契约
# ==============================================================================

## AccountHomeView：账号首页与访客/最近账号快速入口视图
class_name AccountHomeView
extends BaseScreen

const KButtonClass = preload("res://frontend/components/k_button.gd")
const KPageHeaderClass = preload("res://frontend/components/k_page_header.gd")
const KCharacterCardClass = preload("res://frontend/components/k_character_card.gd")

var current_account_id: String = ""
var current_session_token: String = ""

var _header: KPageHeader = null
var _summary_label: Label = null
var _accounts_column: VBoxContainer = null
var _enter_gateway_button: KButton = null
var _guest_login_button: KButton = null
var _switch_account_button: KButton = null

func _ready() -> void:
	_ensure_built()
	refresh_account_home()
	UIIntermediary.adapt_view(self)

func _ensure_built() -> void:
	if _header != null:
		return
	var main_column := KComponentStyleHelper.create_screen_shell(self, DesignTokens.SPACING_MD)

	_header = KPageHeaderClass.new()
	_header.title_key = "ui.account_home.title"
	_header.subtitle_key = "ui.account_home.subtitle"
	connect_managed(_header.back_pressed, _on_back_pressed)
	main_column.add_child(_header)

	_summary_label = KComponentStyleHelper.create_styled_label("ui.common.loading", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	main_column.add_child(_summary_label)

	var action_row := HBoxContainer.new()
	action_row.add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	main_column.add_child(action_row)

	_enter_gateway_button = KButtonClass.new()
	UIIntermediary.resolve(_enter_gateway_button, "ui.account_home.enter_gateway")
	connect_managed(_enter_gateway_button.debounced_pressed, _on_enter_gateway_pressed)
	action_row.add_child(_enter_gateway_button)

	_guest_login_button = KButtonClass.new()
	_guest_login_button.variant = KButtonClass.StyleVariant.SECONDARY
	UIIntermediary.resolve(_guest_login_button, "ui.account_home.guest_login")
	connect_managed(_guest_login_button.debounced_pressed, _on_guest_login_pressed)
	action_row.add_child(_guest_login_button)

	_switch_account_button = KButtonClass.new()
	_switch_account_button.variant = KButtonClass.StyleVariant.SECONDARY
	UIIntermediary.resolve(_switch_account_button, "ui.account_home.switch_account")
	connect_managed(_switch_account_button.debounced_pressed, _on_switch_account_pressed)
	action_row.add_child(_switch_account_button)

	var scroll_container := ScrollContainer.new()
	scroll_container.size_flags_vertical = Control.SIZE_EXPAND_FILL
	main_column.add_child(scroll_container)

	_accounts_column = VBoxContainer.new()
	_accounts_column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_accounts_column.add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	scroll_container.add_child(_accounts_column)

## 进入页面时同步会话参数并向后端拉取脱敏首页模型
func on_screen_enter(screen_parameters: Dictionary = {}) -> void:
	super.on_screen_enter(screen_parameters)
	_sync_navigation_context_properties(screen_parameters)
	refresh_account_home()

## 从后端刷新账号首页脱敏数据快照
func refresh_account_home() -> void:
	var auth_service := ServiceLocator.get_instance().auth()
	if auth_service == null:
		return
	auth_service.get_account_home_async(current_account_id, current_session_token, func(home_reply: Dictionary) -> void:
		if not is_instance_valid(self):
			return
		var raw_data: Variant = home_reply.get("data", home_reply)
		if raw_data is Dictionary:
			apply_snapshot(raw_data as Dictionary)
	)

func _render_from_snapshot() -> void:
	_ensure_built()
	var parsed := AccountHomeSnapshot.from_dictionary(snapshot)
	if parsed.has_active_session:
		current_account_id = parsed.active_account_id
		UIIntermediary.resolve(_summary_label, "ui.account_home.active_user", {"name": parsed.active_username})
	else:
		UIIntermediary.resolve(_summary_label, "ui.account_home.no_session")
	_enter_gateway_button.disabled = current_account_id.is_empty()

	for child_node in _accounts_column.get_children():
		_accounts_column.remove_child(child_node)
		child_node.queue_free()
	for account_entry in parsed.known_accounts:
		if not (account_entry is Dictionary):
			continue
		_append_account_card(account_entry as Dictionary)

func _append_account_card(entry_map: Dictionary) -> void:
	var card_widget := KCharacterCardClass.new()
	card_widget.apply_snapshot({
		"character_id": str(entry_map.get("account_id", "")),
		"character_name": str(entry_map.get("username", "")),
		"level": int(entry_map.get("slot_count", 0)),
		"origin_key": str(entry_map.get("world_state_ref", "")),
		"selected": str(entry_map.get("account_id", "")) == current_account_id
	})
	_accounts_column.add_child(card_widget)

func _on_enter_gateway_pressed() -> void:
	if current_account_id.is_empty():
		return
	AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.WORLD_GATEWAY)
	NavManager.get_instance().push_screen("world_gateway", {
		"account_id": current_account_id,
		"token": current_session_token
	})

func _on_guest_login_pressed() -> void:
	var auth_service := ServiceLocator.get_instance().auth()
	if auth_service == null:
		return
	_guest_login_button.is_loading = true
	auth_service.login_guest_async("", func(guest_reply: Dictionary) -> void:
		if is_instance_valid(_guest_login_button):
			_guest_login_button.is_loading = false
		if bool(guest_reply.get("success", false)):
			current_account_id = str(guest_reply.get("account_id", ""))
			current_session_token = str(guest_reply.get("token", guest_reply.get("session_token", "")))
			AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.WORLD_GATEWAY)
			NavManager.get_instance().push_screen("world_gateway", {
				"account_id": current_account_id,
				"token": current_session_token
			})
		else:
			NavManager.get_instance().show_toast(str(guest_reply.get("error_code", "ERR_GUEST_LOGIN_FAILED")), NavTypes.ToastLevel.ERROR)
	)

func _on_switch_account_pressed() -> void:
	var lifecycle_service := ServiceLocator.get_instance().lifecycle()
	if lifecycle_service != null and not current_account_id.is_empty():
		lifecycle_service.logout_to_menu_async(current_account_id, current_session_token, "", true, func(_logout_reply: Dictionary) -> void:
			AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.AUTHENTICATING)
			NavManager.get_instance().replace_screen("account_entry")
		)
	else:
		AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.AUTHENTICATING)
		NavManager.get_instance().replace_screen("account_entry")

func _on_back_pressed() -> void:
	self.back()
