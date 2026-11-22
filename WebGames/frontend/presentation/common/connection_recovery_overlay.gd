# ==============================================================================
# 模块归属: Frontend / Presentation
# 文件路径: res://frontend/presentation/common/connection_recovery_overlay.gd
# 架构定位: Global Disconnected & Reconnecting Blocking Overlay
# 依赖与触发: 上游: AppRoot / AppLifecycleFSM (DISCONNECTED/RECOVERING) | 下游: LifecycleErrorSnapshot,
# KComponentStyleHelper, DesignTokens
# 职责说明: 在网络中断或会话恢复期阻断底层输入并渲染重连计数，提供重试与退回账号首页信号。
# 退出语义与设计依据: 表现层零网络重试策略推演，严格消费后端与会话状态快照
# ==============================================================================

## ConnectionRecoveryOverlay：全局断线重连与会话异常阻断覆盖层
class_name ConnectionRecoveryOverlay
extends Control

signal retry_requested()
signal return_to_login_requested()

const PANEL_WIDTH: int = 440
const PANEL_HEIGHT: int = 240

var _backdrop: ColorRect = null
var _center_box: CenterContainer = null
var _panel: PanelContainer = null
var _title_label: Label = null
var _message_label: Label = null
var _retry_button: Button = null
var _return_login_button: Button = null

func _ready() -> void:
	visible = false
	mouse_filter = Control.MOUSE_FILTER_STOP
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_ensure_built()

func _exit_tree() -> void:
	if _retry_button != null and is_instance_valid(_retry_button) and _retry_button.pressed.is_connected(_on_retry_pressed):
		_retry_button.pressed.disconnect(_on_retry_pressed)
	if _return_login_button != null and is_instance_valid(_return_login_button) and _return_login_button.pressed.is_connected(_on_return_login_pressed):
		_return_login_button.pressed.disconnect(_on_return_login_pressed)

func _ensure_built() -> void:
	if _panel != null:
		return
	_backdrop = ColorRect.new()
	_backdrop.color = DesignTokens.COLOR_BACKDROP_MASK
	_backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(_backdrop)

	_center_box = CenterContainer.new()
	_center_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(_center_box)

	_panel = PanelContainer.new()
	_panel.custom_minimum_size = Vector2(PANEL_WIDTH, PANEL_HEIGHT)
	_panel.add_theme_stylebox_override(
		"panel",
		KComponentStyleHelper.acquire_box("k_recovery_overlay_panel", DesignTokens.COLOR_SURFACE_PANEL, DesignTokens.COLOR_WARNING_DEFAULT, 8, 2)
	)
	_center_box.add_child(_panel)

	var column_box := VBoxContainer.new()
	column_box.add_theme_constant_override("separation", DesignTokens.SPACING_MD)
	_panel.add_child(column_box)

	_title_label = KComponentStyleHelper.create_styled_label("ui.overlay.recovery.title", DesignTokens.FONT_SIZE_TITLE_MD, DesignTokens.COLOR_WARNING_DEFAULT)
	_title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	column_box.add_child(_title_label)

	_message_label = KComponentStyleHelper.create_styled_label("ui.overlay.recovery.message", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	_message_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_message_label.size_flags_vertical = Control.SIZE_EXPAND_FILL
	column_box.add_child(_message_label)

	var button_row := HBoxContainer.new()
	button_row.alignment = BoxContainer.ALIGNMENT_CENTER
	button_row.add_theme_constant_override("separation", DesignTokens.SPACING_MD)
	column_box.add_child(button_row)

	_retry_button = Button.new()
	UIIntermediary.resolve(_retry_button, "ui.common.retry")
	_retry_button.pressed.connect(_on_retry_pressed)
	button_row.add_child(_retry_button)

	_return_login_button = Button.new()
	UIIntermediary.resolve(_return_login_button, "ui.overlay.recovery.return_login")
	_return_login_button.pressed.connect(_on_return_login_pressed)
	button_row.add_child(_return_login_button)

## 注入故障恢复快照并显示断线重连阻断遮罩
func show_recovery(error_payload: Dictionary = {}) -> void:
	_ensure_built()
	var parsed := LifecycleErrorSnapshot.from_dictionary(error_payload)
	var title_key := parsed.title_key if not parsed.title_key.is_empty() else "ui.overlay.recovery.title"
	var message_key := parsed.message_key if not parsed.message_key.is_empty() else "ui.overlay.recovery.message"
	KComponentStyleHelper.resolve_optional_label(_title_label, title_key)
	KComponentStyleHelper.resolve_optional_label(_message_label, message_key)
	_retry_button.visible = parsed.is_retryable
	visible = true

## 隐藏断线重连遮罩并放行底层交互
func hide_recovery() -> void:
	visible = false

func _on_retry_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	retry_requested.emit()

func _on_return_login_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	hide_recovery()
	return_to_login_requested.emit()
