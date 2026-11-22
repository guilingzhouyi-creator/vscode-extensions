# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_text_input.gd
# 架构定位: Reusable Form Input Component (KTextInput)
# 依赖与触发: 上游: 账号认证/设置/兑换码/检索表单 | 下游: KComponentStyleHelper, DesignTokens, UIAudioBridge,
# UIIntermediary
# 职责说明: 封装标准标签、受控输入框、可选密文切换与仅展示态错误提示槽，严禁承担服务端鉴权裁决。
# 退出语义与设计依据: 高复用原子输入组件契约与节点析构对称解绑原则
# ==============================================================================

## KTextInput：带标签、密码显隐与只读错误提示槽的可复用表单输入组件
class_name KTextInput
extends VBoxContainer

signal text_changed_clean(current_text: String)
signal text_submitted_clean(current_text: String)

@export var field_identifier: String = ""
@export var label_key: String = ""
@export var placeholder_key: String = ""
@export var secret_mode: bool = false
@export var allow_clear: bool = true

var _title_label: Label = null
var _input_edit: LineEdit = null
var _toggle_secret_button: Button = null
var _error_label: Label = null
var _input_row: HBoxContainer = null

func _ready() -> void:
	_ensure_built()
	_refresh_labels()

func _exit_tree() -> void:
	if _input_edit != null and is_instance_valid(_input_edit):
		if _input_edit.text_changed.is_connected(_on_edit_text_changed):
			_input_edit.text_changed.disconnect(_on_edit_text_changed)
		if _input_edit.text_submitted.is_connected(_on_edit_text_submitted):
			_input_edit.text_submitted.disconnect(_on_edit_text_submitted)
	if _toggle_secret_button != null and is_instance_valid(_toggle_secret_button):
		if _toggle_secret_button.pressed.is_connected(_on_toggle_secret_pressed):
			_toggle_secret_button.pressed.disconnect(_on_toggle_secret_pressed)

func _ensure_built() -> void:
	if _input_edit != null:
		return
	add_theme_constant_override("separation", DesignTokens.SPACING_XS)
	_title_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_TEXT_SECONDARY)
	add_child(_title_label)

	_input_row = HBoxContainer.new()
	_input_row.add_theme_constant_override("separation", DesignTokens.SPACING_XS)
	add_child(_input_row)

	_input_edit = LineEdit.new()
	_input_edit.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_input_edit.secret = secret_mode
	_input_edit.clear_button_enabled = allow_clear
	_input_edit.add_theme_stylebox_override(
		"normal",
		KComponentStyleHelper.acquire_box("k_input_normal", DesignTokens.COLOR_SURFACE_CARD, DesignTokens.COLOR_BORDER_DEFAULT)
	)
	_input_edit.add_theme_stylebox_override(
		"focus",
		KComponentStyleHelper.acquire_box("k_input_focus", DesignTokens.COLOR_SURFACE_CARD, DesignTokens.COLOR_PRIMARY)
	)
	_input_edit.text_changed.connect(_on_edit_text_changed)
	_input_edit.text_submitted.connect(_on_edit_text_submitted)
	_input_row.add_child(_input_edit)

	_toggle_secret_button = Button.new()
	_toggle_secret_button.visible = secret_mode
	UIIntermediary.resolve(_toggle_secret_button, "ui.common.show_secret")
	_toggle_secret_button.pressed.connect(_on_toggle_secret_pressed)
	_input_row.add_child(_toggle_secret_button)

	_error_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_DANGER_DEFAULT)
	_error_label.visible = false
	add_child(_error_label)

func _refresh_labels() -> void:
	if _title_label == null:
		return
	_title_label.visible = not label_key.is_empty()
	KComponentStyleHelper.resolve_optional_label(_title_label, label_key)
	if _input_edit != null and not placeholder_key.is_empty():
		UIIntermediary.resolve_placeholder(_input_edit, placeholder_key)

## 注入统一组件属性字典（label_key / hint_key / disabled / payload.secret）
func apply_props(props_payload: Dictionary) -> void:
	_ensure_built()
	label_key = str(props_payload.get("label_key", label_key))
	placeholder_key = str(props_payload.get("hint_key", placeholder_key))
	var nested_payload: Variant = props_payload.get("payload", {})
	if nested_payload is Dictionary:
		secret_mode = bool((nested_payload as Dictionary).get("secret", secret_mode))
		if (nested_payload as Dictionary).has("text"):
			set_text(str((nested_payload as Dictionary).get("text", "")))
	if _input_edit != null:
		_input_edit.editable = not bool(props_payload.get("disabled", false))
		_input_edit.secret = secret_mode
	if _toggle_secret_button != null:
		_toggle_secret_button.visible = secret_mode
	_refresh_labels()

## 读取当前经首尾空白裁剪的输入文本
func get_text() -> String:
	if _input_edit == null:
		return ""
	return _input_edit.text.strip_edges()

## 设置输入框当前文本内容
func set_text(target_text: String) -> void:
	_ensure_built()
	_input_edit.text = target_text

## 展示或清空由后端返回的错误提示键（空串自动隐藏）
func apply_error_key(error_key: String) -> void:
	_ensure_built()
	if error_key.is_empty():
		_error_label.text = ""
		_error_label.visible = false
		return
	KComponentStyleHelper.resolve_optional_label(_error_label, error_key)
	_error_label.visible = true

func _on_edit_text_changed(next_text: String) -> void:
	apply_error_key("")
	text_changed_clean.emit(next_text.strip_edges())

func _on_edit_text_submitted(submitted_text: String) -> void:
	text_submitted_clean.emit(submitted_text.strip_edges())

func _on_toggle_secret_pressed() -> void:
	if _input_edit == null:
		return
	_input_edit.secret = not _input_edit.secret
	UIAudioBridge.get_instance().play_click()
