# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_toggle.gd
# 架构定位: Reusable Toggle Switch Component (KToggle)
# 依赖与触发: 上游: 设置中心/自动存盘/筛选选项 | 下游: DesignTokens, UIAudioBridge, UIIntermediary
# 职责说明: 封装统一开关按钮控件，支持绑定语义 setting_key 与自动音效触发。
# 退出语义与设计依据: 高复用原子开关契约与对称信号解绑原则
# ==============================================================================

## KToggle：支持语义设置键映射与统一音效的复用开关组件
class_name KToggle
extends HBoxContainer

signal toggled_with_key(setting_key: String, is_enabled: bool)

@export var setting_key: String = ""
@export var label_key: String = ""

var _toggle_button: CheckButton = null

func _ready() -> void:
	_ensure_built()
	_refresh_text()

func _exit_tree() -> void:
	if _toggle_button != null and is_instance_valid(_toggle_button):
		if _toggle_button.toggled.is_connected(_on_button_toggled):
			_toggle_button.toggled.disconnect(_on_button_toggled)

func _ensure_built() -> void:
	if _toggle_button != null:
		return
	_toggle_button = CheckButton.new()
	_toggle_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_toggle_button.add_theme_color_override("font_color", DesignTokens.COLOR_TEXT_DEFAULT)
	_toggle_button.toggled.connect(_on_button_toggled)
	add_child(_toggle_button)

func _refresh_text() -> void:
	if _toggle_button == null:
		return
	if label_key.begins_with("ui."):
		UIIntermediary.resolve(_toggle_button, label_key)
	elif not label_key.is_empty():
		_toggle_button.text = label_key

## 注入统一组件属性（label_key / disabled / payload.setting_key / payload.pressed）
func apply_props(props_payload: Dictionary) -> void:
	_ensure_built()
	label_key = str(props_payload.get("label_key", label_key))
	var nested_payload: Variant = props_payload.get("payload", {})
	if nested_payload is Dictionary:
		setting_key = str((nested_payload as Dictionary).get("setting_key", setting_key))
		if (nested_payload as Dictionary).has("pressed"):
			set_toggled_no_signal(bool((nested_payload as Dictionary).get("pressed", false)))
	_toggle_button.disabled = bool(props_payload.get("disabled", false))
	_refresh_text()

## 无信号静默同步开关状态（用于快照回填，防触发回写请求）
func set_toggled_no_signal(is_enabled: bool) -> void:
	_ensure_built()
	_toggle_button.set_pressed_no_signal(is_enabled)

## 获取当前开关激活状态
func is_toggled() -> bool:
	return _toggle_button != null and _toggle_button.button_pressed

func _on_button_toggled(is_enabled: bool) -> void:
	UIAudioBridge.get_instance().play_click()
	toggled_with_key.emit(setting_key, is_enabled)
