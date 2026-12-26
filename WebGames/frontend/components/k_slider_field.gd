# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_slider_field.gd
# 架构定位: Reusable Labeled Slider with Numeric Readout & Mute Toggle (KSliderField)
# 依赖与触发: 上游: 设置中心/音量与回放控制条 | 下游: KComponentStyleHelper, DesignTokens, UIAudioBridge, UIIntermediary
# 职责说明: 组合标题、滑块、百分比/数值标签与可选静音开关，消除手写多节点拼装重复。
# 退出语义与设计依据: 高复用滑块控件契约与析构对称清理原则
# ==============================================================================

## KSliderField：整合标题、滑块、读数与静音联动的可复用表单字段组件
class_name KSliderField
extends HBoxContainer

signal slider_value_changed(field_key: String, current_value: float)
signal slider_mute_toggled(field_key: String, is_muted: bool)

const PERCENT_SCALE: float = 100.0

@export var field_key: String = ""
@export var label_key: String = ""
@export var show_mute_toggle: bool = true
@export var display_as_percent: bool = true

var _title_label: Label = null
var _slider_control: HSlider = null
var _readout_label: Label = null
var _mute_checkbox: CheckBox = null

func _ready() -> void:
	_ensure_built()
	_refresh_readout(_slider_control.value)

func _exit_tree() -> void:
	if _slider_control != null and is_instance_valid(_slider_control):
		if _slider_control.value_changed.is_connected(_on_slider_changed):
			_slider_control.value_changed.disconnect(_on_slider_changed)
	if _mute_checkbox != null and is_instance_valid(_mute_checkbox):
		if _mute_checkbox.toggled.is_connected(_on_mute_toggled):
			_mute_checkbox.toggled.disconnect(_on_mute_toggled)

func _ensure_built() -> void:
	if _slider_control != null:
		return
	add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	_title_label = KComponentStyleHelper.create_styled_label(label_key, DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	_title_label.custom_minimum_size = Vector2(DesignTokens.SPACING_XXL * 2, 0)
	add_child(_title_label)

	_slider_control = HSlider.new()
	_slider_control.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_slider_control.min_value = 0.0
	_slider_control.max_value = 1.0
	_slider_control.step = 0.01
	_slider_control.value = 1.0
	_slider_control.value_changed.connect(_on_slider_changed)
	add_child(_slider_control)

	_readout_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_TEXT_SECONDARY)
	_readout_label.custom_minimum_size = Vector2(DesignTokens.SPACING_XXL, 0)
	_readout_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	add_child(_readout_label)

	_mute_checkbox = CheckBox.new()
	_mute_checkbox.visible = show_mute_toggle
	UIIntermediary.resolve(_mute_checkbox, "ui.fe15.audio.mute")
	_mute_checkbox.toggled.connect(_on_mute_toggled)
	add_child(_mute_checkbox)

## 注入统一组件属性（label_key / payload.{field_key, min_value, max_value, step, value, muted, show_mute}）
func apply_props(props_payload: Dictionary) -> void:
	_ensure_built()
	label_key = str(props_payload.get("label_key", label_key))
	KComponentStyleHelper.resolve_optional_label(_title_label, label_key)
	var nested_payload: Variant = props_payload.get("payload", {})
	if nested_payload is Dictionary:
		var detail_map := nested_payload as Dictionary
		field_key = str(detail_map.get("field_key", field_key))
		_slider_control.min_value = float(detail_map.get("min_value", _slider_control.min_value))
		_slider_control.max_value = float(detail_map.get("max_value", _slider_control.max_value))
		_slider_control.step = float(detail_map.get("step", _slider_control.step))
		show_mute_toggle = bool(detail_map.get("show_mute", show_mute_toggle))
		_mute_checkbox.visible = show_mute_toggle
		if detail_map.has("value"):
			set_value_no_signal(float(detail_map.get("value", _slider_control.value)))
		if detail_map.has("muted"):
			set_muted_no_signal(bool(detail_map.get("muted", false)))
	_slider_control.editable = not bool(props_payload.get("disabled", false)) and not _mute_checkbox.button_pressed

## 无信号静默更新滑块数值并刷新读数展示
func set_value_no_signal(next_value: float) -> void:
	_ensure_built()
	_slider_control.set_value_no_signal(next_value)
	_refresh_readout(_slider_control.value)

## 无信号静默更新静音复选状态并锁定滑块编辑态
func set_muted_no_signal(muted_state: bool) -> void:
	_ensure_built()
	_mute_checkbox.set_pressed_no_signal(muted_state)
	_slider_control.editable = not muted_state

## 获取当前滑块值
func get_current_value() -> float:
	return _slider_control.value if _slider_control != null else 0.0

## 获取当前静音勾选状态
func is_muted() -> bool:
	return _mute_checkbox != null and _mute_checkbox.button_pressed

func _refresh_readout(next_value: float) -> void:
	if _readout_label == null:
		return
	if display_as_percent:
		UIIntermediary.resolve(_readout_label, "ui.fe15.audio.volume_value", {"percent": int(round(next_value * PERCENT_SCALE))})
	else:
		_readout_label.text = str(snapped(next_value, _slider_control.step))

func _on_slider_changed(next_value: float) -> void:
	_refresh_readout(next_value)
	slider_value_changed.emit(field_key, next_value)

func _on_mute_toggled(muted_state: bool) -> void:
	UIAudioBridge.get_instance().play_click()
	_slider_control.editable = not muted_state
	slider_mute_toggled.emit(field_key, muted_state)
