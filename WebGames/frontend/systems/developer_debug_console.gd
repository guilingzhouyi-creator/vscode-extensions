# ==============================================================================
# 模块归属: 前端系统层 (Frontend · DebugLayer Developer Console)
# 文件路径: res://frontend/systems/developer_debug_console.gd
# 架构定位: DebugLayer Isolated Developer Console (Permission-Gated)
# 依赖与触发: 上游: AppRoot/AppBootstrap (DebugLayer) | 下游: ServiceLocator.chat_command(),
# KComponentStyleHelper
# 职责说明: 将开发者 GM 指令台隔离在 DebugLayer，默认隐藏且仅凭后端指令鉴权回执展示结果。
# 退出语义与设计依据: 玩家发行端隔离与服务端权限裁决边界契约
# ==============================================================================

## DeveloperDebugConsole：挂载于 DebugLayer 的授权隔离开发调试台
class_name DeveloperDebugConsole
extends PanelContainer

const CONSOLE_WIDTH: int = 540
const CONSOLE_HEIGHT: int = 320

var _command_input: LineEdit = null
var _execute_button: Button = null
var _close_button: Button = null
var _output_rich: RichTextLabel = null

func _ready() -> void:
	visible = false
	custom_minimum_size = Vector2(CONSOLE_WIDTH, CONSOLE_HEIGHT)
	set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
	_ensure_built()

func _exit_tree() -> void:
	if _execute_button != null and is_instance_valid(_execute_button) and _execute_button.pressed.is_connected(_on_execute_pressed):
		_execute_button.pressed.disconnect(_on_execute_pressed)
	if _close_button != null and is_instance_valid(_close_button) and _close_button.pressed.is_connected(_on_close_pressed):
		_close_button.pressed.disconnect(_on_close_pressed)

func _ensure_built() -> void:
	if _command_input != null:
		return
	add_theme_stylebox_override(
		"panel",
		KComponentStyleHelper.acquire_box("k_debug_console_panel", DesignTokens.COLOR_SURFACE_PANEL, DesignTokens.COLOR_ACCENT_CRIT, 6, 2)
	)
	var column_box := VBoxContainer.new()
	column_box.add_theme_constant_override("separation", DesignTokens.SPACING_XS)
	add_child(column_box)

	var header_row := HBoxContainer.new()
	column_box.add_child(header_row)
	var title_label := KComponentStyleHelper.create_styled_label("ui.debug.console_title", DesignTokens.FONT_SIZE_TITLE_SM, DesignTokens.COLOR_ACCENT_CRIT)
	title_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header_row.add_child(title_label)

	_close_button = Button.new()
	UIIntermediary.resolve(_close_button, "ui.common.close")
	_close_button.pressed.connect(_on_close_pressed)
	header_row.add_child(_close_button)

	var input_row := HBoxContainer.new()
	input_row.add_theme_constant_override("separation", DesignTokens.SPACING_XS)
	column_box.add_child(input_row)

	_command_input = LineEdit.new()
	_command_input.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UIIntermediary.resolve_placeholder(_command_input, "ui.debug.command_ph")
	input_row.add_child(_command_input)

	_execute_button = Button.new()
	UIIntermediary.resolve(_execute_button, "ui.debug.execute")
	_execute_button.pressed.connect(_on_execute_pressed)
	input_row.add_child(_execute_button)

	_output_rich = RichTextLabel.new()
	_output_rich.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_output_rich.bbcode_enabled = true
	column_box.add_child(_output_rich)

## 切换调试控制台显隐（仅在后端指令权限通道下生效）
func toggle_console() -> void:
	_ensure_built()
	visible = not visible

## 提交一条开发命令至后端 ServiceLocator.chat_command().execute_command 并打印只读回执
func submit_command(command_line: String) -> Dictionary:
	_ensure_built()
	var trimmed_line := command_line.strip_edges()
	if trimmed_line.is_empty():
		return {"success": false, "error_code": "ERR_EMPTY_COMMAND"}
	var command_service := ServiceLocator.get_instance().chat_command()
	if command_service == null:
		return {"success": false, "error_code": "ERR_SERVICE_UNAVAILABLE"}
	var reply_payload: Dictionary = command_service.execute_command(trimmed_line)
	if _output_rich != null:
		_output_rich.append_text("> %s\n%s\n" % [trimmed_line, JSON.stringify(reply_payload)])
	return reply_payload

func _on_execute_pressed() -> void:
	if _command_input == null:
		return
	submit_command(_command_input.text)
	_command_input.clear()

func _on_close_pressed() -> void:
	visible = false
