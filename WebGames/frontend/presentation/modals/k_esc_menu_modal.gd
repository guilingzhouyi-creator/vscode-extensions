# ==============================================================================
# 模块归属: 前端表现层模态弹窗 (Frontend · Presentation Modals)
# 文件路径: res://frontend/presentation/modals/k_esc_menu_modal.gd
# 架构定位: BaseModal Subclass / Authoritative ESC Pause Menu Modal
# 依赖与触发: 上游: MainHUDSubpanels 暂停调度 | 下游: EscMenuStateSnapshot, KComponentStyleHelper, DesignTokens
# 职责说明: 纯呈现 ESC 暂停系统菜单，按后端 EscMenuStateSnapshot 启用动作并向宿主转发交互指令。
# 退出语义与设计依据: 表现层零业务判断与生命周期模态栈安全退场原则
# ==============================================================================

## KEscMenuModal：受后端 EscMenuStateSnapshot 驱动的 ESC 暂停模态菜单
class_name KEscMenuModal
extends BaseModal

signal esc_action_requested(action_name: String)

const MODAL_WIDTH: int = 360
const MODAL_HEIGHT: int = 380

var _column_box: VBoxContainer = null
var _title_label: Label = null
var _status_label: Label = null
var _action_buttons: Dictionary = {}

func _ready() -> void:
	_ensure_built()
	_refresh_menu_state()

func _exit_tree() -> void:
	for action_key in _action_buttons.keys():
		var button_control := _action_buttons[action_key] as Button
		if button_control != null and is_instance_valid(button_control):
			for connection_info in button_control.pressed.get_connections():
				button_control.pressed.disconnect(connection_info.callable)

func _ensure_built() -> void:
	if _column_box != null:
		return
	_column_box = KComponentStyleHelper.create_modal_shell(self, Vector2(MODAL_WIDTH, MODAL_HEIGHT), "k_esc_modal_surface", DesignTokens.COLOR_PRIMARY, DesignTokens.SPACING_SM)

	_title_label = KComponentStyleHelper.create_styled_label("ui.fe02.menu.title", DesignTokens.FONT_SIZE_TITLE_MD, DesignTokens.COLOR_ACCENT_GOLD)
	_title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_column_box.add_child(_title_label)

	_status_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_TEXT_SECONDARY)
	_status_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_column_box.add_child(_status_label)

	var button_specs := [
		["resume", "ui.esc.action.resume"],
		["save", "ui.esc.action.save"],
		["settings", "ui.fe02.menu.settings"],
		["exit_gateway", "ui.esc.action.exit_gateway"],
		["logout_account", "ui.esc.action.logout_account"],
		["quit_game", "ui.esc.action.quit_game"],
	]
	for spec_entry in button_specs:
		_mount_action_button(str(spec_entry[0]), str(spec_entry[1]), _column_box)

func _mount_action_button(action_key: String, label_key: String, parent_column: VBoxContainer) -> void:
	var button_control := Button.new()
	UIIntermediary.resolve(button_control, label_key)
	button_control.pressed.connect(_on_action_button_pressed.bind(action_key))
	parent_column.add_child(button_control)
	_action_buttons[action_key] = button_control

func _render_from_snapshot() -> void:
	_ensure_built()
	_refresh_menu_state()

func _refresh_menu_state() -> void:
	if _status_label == null:
		return
	var parsed := EscMenuStateSnapshot.from_dictionary(snapshot)
	var status_key := parsed.readiness_reason_key
	if status_key.is_empty():
		status_key = "ui.esc.status.paused" if parsed.is_paused else "ui.esc.status.ready"
	KComponentStyleHelper.resolve_optional_label(_status_label, status_key)
	var save_button: Button = _action_buttons.get("save") as Button
	if save_button != null:
		var save_allowed := parsed.allowed_actions.is_empty() or parsed.is_action_allowed("ESC_SAVE_GAME")
		save_button.disabled = not (parsed.can_save and parsed.is_ready and save_allowed)

func _on_action_button_pressed(action_name: String) -> void:
	UIAudioBridge.get_instance().play_click()
	esc_action_requested.emit(action_name)
