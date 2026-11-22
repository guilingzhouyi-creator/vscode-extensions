# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_keybind_capture_button.gd
# 架构定位: Reusable Keybind Capture Button Component (KKeybindCaptureButton)
# 依赖与触发: 上游: 设置中心按键页 | 下游: KComponentStyleHelper, DesignTokens, UIAudioBridge, UIIntermediary
# 职责说明: 捕获用户按下键盘/鼠标事件并向上提交标准化键码载荷，由上层同步 InputMap 与后端持久化。
# 退出语义与设计依据: 退出监听态或节点销毁时自动关闭未处理输入钩子，避免抢占全局按键
# ==============================================================================

## KKeybindCaptureButton：可点击进入等待输入态并捕获键位绑定的原子按钮组件
class_name KKeybindCaptureButton
extends Button

signal keybind_captured(action_identifier: String, binding_payload: Dictionary)

@export var action_identifier: String = ""
@export var binding_display: String = ""

var _is_capturing: bool = false

func _ready() -> void:
	set_process_input(false)
	pressed.connect(_on_pressed)
	_refresh_visual()

func _exit_tree() -> void:
	_is_capturing = false
	set_process_input(false)
	if pressed.is_connected(_on_pressed):
		pressed.disconnect(_on_pressed)

func _input(input_event: InputEvent) -> void:
	if not _is_capturing:
		return
	if input_event is InputEventKey:
		var key_event := input_event as InputEventKey
		if not key_event.pressed or key_event.echo:
			return
		get_viewport().set_input_as_handled()
		if key_event.keycode == KEY_ESCAPE:
			cancel_capture()
			return
		var key_label := OS.get_keycode_string(key_event.keycode)
		_commit_capture({
			"input_type": "key",
			"keycode": int(key_event.keycode),
			"display": key_label
		})
	elif input_event is InputEventMouseButton:
		var mouse_event := input_event as InputEventMouseButton
		if not mouse_event.pressed:
			return
		get_viewport().set_input_as_handled()
		_commit_capture({
			"input_type": "mouse",
			"button_index": int(mouse_event.button_index),
			"display": "MOUSE_%d" % int(mouse_event.button_index)
		})

## 注入统一组件属性（payload.{action_identifier, binding_display}）
func apply_props(props_payload: Dictionary) -> void:
	var nested_payload: Variant = props_payload.get("payload", {})
	if nested_payload is Dictionary:
		var detail_map := nested_payload as Dictionary
		action_identifier = str(detail_map.get("action_identifier", action_identifier))
		binding_display = str(detail_map.get("binding_display", binding_display))
	disabled = bool(props_payload.get("disabled", false))
	_refresh_visual()

## 取消当前键位捕获并恢复原显示文案
func cancel_capture() -> void:
	_is_capturing = false
	set_process_input(false)
	_refresh_visual()

## 查询是否处于等待按键捕获态
func is_capturing() -> bool:
	return _is_capturing

## 直接从后端设置快照同步键位显示文本（不触发重绑定信号）
func apply_binding_display(display_text: String) -> void:
	binding_display = display_text
	_is_capturing = false
	set_process_input(false)
	_refresh_visual()

func _commit_capture(binding_payload: Dictionary) -> void:
	_is_capturing = false
	set_process_input(false)
	binding_display = str(binding_payload.get("display", ""))
	_refresh_visual()
	UIAudioBridge.get_instance().play_success()
	keybind_captured.emit(action_identifier, binding_payload)

func _refresh_visual() -> void:
	if _is_capturing:
		UIIntermediary.resolve(self, "ui.fe15.keys.press_any_key")
		add_theme_stylebox_override(
			"normal",
			KComponentStyleHelper.acquire_box("k_keybind_capturing", DesignTokens.COLOR_PRIMARY, DesignTokens.COLOR_ACCENT_GOLD)
		)
	else:
		text = binding_display if not binding_display.is_empty() else UIIntermediary.text("ui.fe15.keys.unbound")
		add_theme_stylebox_override(
			"normal",
			KComponentStyleHelper.acquire_box("k_keybind_idle", DesignTokens.COLOR_SURFACE_CARD, DesignTokens.COLOR_BORDER_DEFAULT)
		)

func _on_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	_is_capturing = true
	set_process_input(true)
	_refresh_visual()
