# ==============================================================================
# 模块归属: 前端联机大厅与匹配视图域 (Frontend · MultiplayerLobbyView · LOBBY/MATCHMAKING)
# 文件路径: res://frontend/views/multiplayer_lobby/multiplayer_lobby_view.gd
# 架构定位: BaseScreen 视图控制器；承接 AppLifecycleFSM.LOBBY 与 MATCHMAKING 状态
# 依赖与触发: 上游: WorldGatewayView / MainHUDView | 下游: ServiceLocator.world(), KCharacterCard,
# KStatePanel, KPageHeader
# 职责说明: 纯渲染联机房间队列、队友摘要卡片与后端匹配等待态，不在前端自裁定匹配结果。
# 退出语义与设计依据: 表现层零匹配仲裁与单向快照注入契约
# ==============================================================================

## MultiplayerLobbyView：联机房间大厅与匹配队列等待视图
class_name MultiplayerLobbyView
extends BaseScreen

const KButtonClass = preload("res://frontend/components/k_button.gd")
const KPageHeaderClass = preload("res://frontend/components/k_page_header.gd")
const KCharacterCardClass = preload("res://frontend/components/k_character_card.gd")
const KStatePanelClass = preload("res://frontend/components/k_state_panel.gd")

var current_account_id: String = ""
var current_session_token: String = ""

var _header: KPageHeader = null
var _state_panel: KStatePanel = null
var _members_column: VBoxContainer = null
var _match_button: KButton = null
var _refresh_button: KButton = null
var _is_matchmaking: bool = false

func _ready() -> void:
	_ensure_built()
	refresh_realms()
	UIIntermediary.adapt_view(self)

func _ensure_built() -> void:
	if _header != null:
		return
	var main_column := KComponentStyleHelper.create_screen_shell(self, DesignTokens.SPACING_SM)

	_header = KPageHeaderClass.new()
	_header.title_key = "ui.lobby.title"
	_header.subtitle_key = "ui.lobby.subtitle"
	connect_managed(_header.back_pressed, _on_back_pressed)
	main_column.add_child(_header)

	var action_row := HBoxContainer.new()
	action_row.add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	main_column.add_child(action_row)

	_match_button = KButtonClass.new()
	UIIntermediary.resolve(_match_button, "ui.lobby.start_match")
	connect_managed(_match_button.debounced_pressed, _on_match_pressed)
	action_row.add_child(_match_button)

	_refresh_button = KButtonClass.new()
	_refresh_button.variant = KButtonClass.StyleVariant.SECONDARY
	UIIntermediary.resolve(_refresh_button, "ui.lobby.refresh")
	connect_managed(_refresh_button.debounced_pressed, _on_refresh_pressed)
	action_row.add_child(_refresh_button)

	var body_host := Control.new()
	body_host.size_flags_vertical = Control.SIZE_EXPAND_FILL
	main_column.add_child(body_host)

	var scroll_box := ScrollContainer.new()
	scroll_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_members_column = VBoxContainer.new()
	_members_column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_members_column.add_theme_constant_override("separation", DesignTokens.SPACING_XS)
	scroll_box.add_child(_members_column)
	body_host.add_child(scroll_box)

	_state_panel = KStatePanelClass.new()
	body_host.add_child(_state_panel)

## 进入联机大厅时同步会话凭证并刷新实境节点列表
func on_screen_enter(screen_parameters: Dictionary = {}) -> void:
	super.on_screen_enter(screen_parameters)
	_sync_navigation_context_properties(screen_parameters)
	AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.LOBBY)
	refresh_realms()

## 从后端拉取远程实境列表刷新大厅展示
func refresh_realms() -> void:
	var world_service := ServiceLocator.get_instance().world()
	if world_service == null:
		return
	_state_panel.set_state(KStatePanelClass.State.LOADING)
	world_service.list_remote_realms_async(current_account_id, current_session_token, func(realms_reply: Dictionary) -> void:
		if not is_instance_valid(self):
			return
		if not bool(realms_reply.get("success", false)):
			_state_panel.set_state(KStatePanelClass.State.ERROR)
			return
		var data_section: Dictionary = realms_reply.get("data", realms_reply) as Dictionary
		apply_snapshot(data_section)
	)

func _render_from_snapshot() -> void:
	_ensure_built()
	for child_node in _members_column.get_children():
		_members_column.remove_child(child_node)
		child_node.queue_free()
	var realms: Variant = snapshot.get("realms", snapshot.get("members", []))
	if not (realms is Array) or (realms as Array).is_empty():
		_state_panel.set_state(KStatePanelClass.State.EMPTY)
		return
	for realm_entry in (realms as Array):
		if not (realm_entry is Dictionary):
			continue
		_append_realm_card(realm_entry as Dictionary)
	_state_panel.set_state(KStatePanelClass.State.READY)

func _append_realm_card(entry_map: Dictionary) -> void:
	var card_widget := KCharacterCardClass.new()
	card_widget.apply_snapshot({
		"character_id": str(entry_map.get("realm_id", entry_map.get("character_id", ""))),
		"character_name": str(entry_map.get("realm_name", entry_map.get("name", ""))),
		"level": int(entry_map.get("online_count", entry_map.get("level", 1))),
		"origin_key": str(entry_map.get("status", "ONLINE"))
	})
	_members_column.add_child(card_widget)

func _on_match_pressed() -> void:
	_is_matchmaking = not _is_matchmaking
	if _is_matchmaking:
		AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.MATCHMAKING)
		UIIntermediary.resolve(_match_button, "ui.lobby.cancel_match")
		_state_panel.set_state(KStatePanelClass.State.LOADING)
	else:
		AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.LOBBY)
		UIIntermediary.resolve(_match_button, "ui.lobby.start_match")
		_state_panel.set_state(KStatePanelClass.State.READY)

func _on_refresh_pressed() -> void:
	refresh_realms()

func _on_back_pressed() -> void:
	AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.IN_GAME)
	self.back()
