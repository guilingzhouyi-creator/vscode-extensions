# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_dropdown.gd
# 架构定位: Reusable Dropdown Selector Component (KDropdown)
# 依赖与触发: 上游: 设置/创角/筛选表单 | 下游: KComponentStyleHelper, DesignTokens, UIAudioBridge, UIIntermediary
# 职责说明: 封装带语义 OptionId 列表的下拉选择框，支持 i18n 自动解析与统一变更信号。
# 退出语义与设计依据: 高复用表单选择契约与析构信号对称清理原则
# ==============================================================================

## KDropdown：带语义标识映射的统一主题下拉选择组件
class_name KDropdown
extends HBoxContainer

signal option_selected_identifier(option_identifier: String, option_position: int)

@export var label_key: String = ""

var _title_label: Label = null
var _option_button: OptionButton = null
var _option_identifiers: Array[String] = []

func _ready() -> void:
	_ensure_built()
	KComponentStyleHelper.resolve_optional_label(_title_label, label_key)

func _exit_tree() -> void:
	if _option_button != null and is_instance_valid(_option_button):
		if _option_button.item_selected.is_connected(_on_item_selected):
			_option_button.item_selected.disconnect(_on_item_selected)

func _ensure_built() -> void:
	if _option_button != null:
		return
	add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	_title_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	_title_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	add_child(_title_label)

	_option_button = OptionButton.new()
	_option_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_option_button.add_theme_stylebox_override(
		"normal",
		KComponentStyleHelper.acquire_box("k_dropdown_normal", DesignTokens.COLOR_SURFACE_CARD, DesignTokens.COLOR_BORDER_DEFAULT)
	)
	_option_button.item_selected.connect(_on_item_selected)
	add_child(_option_button)

## 注入统一组件属性（label_key / payload.options / payload.selected_id）
func apply_props(props_payload: Dictionary) -> void:
	_ensure_built()
	label_key = str(props_payload.get("label_key", label_key))
	KComponentStyleHelper.resolve_optional_label(_title_label, label_key)
	_title_label.visible = not label_key.is_empty()
	_option_button.disabled = bool(props_payload.get("disabled", false))
	var nested_payload: Variant = props_payload.get("payload", {})
	if nested_payload is Dictionary:
		var raw_options: Variant = (nested_payload as Dictionary).get("options", [])
		if raw_options is Array:
			set_options(raw_options as Array)
		var target_identifier := str((nested_payload as Dictionary).get("selected_id", ""))
		if not target_identifier.is_empty():
			select_by_identifier(target_identifier)

## 设置候选选项条目列表（元素形如 {id, label_key} 或 {id, text}）
func set_options(option_entries: Array) -> void:
	_ensure_built()
	_option_button.clear()
	_option_identifiers.clear()
	for option_entry in option_entries:
		if option_entry is Dictionary:
			var entry_map := option_entry as Dictionary
			var identifier_text := str(entry_map.get("id", entry_map.get("code", "")))
			var display_key := str(entry_map.get("label_key", entry_map.get("name_key", entry_map.get("text", identifier_text))))
			var resolved_text := UIIntermediary.text(display_key) if display_key.begins_with("ui.") else display_key
			_option_identifiers.append(identifier_text)
			_option_button.add_item(resolved_text)
		else:
			var fallback_text := str(option_entry)
			_option_identifiers.append(fallback_text)
			_option_button.add_item(fallback_text)

## 按语义标识选中对应下拉项
func select_by_identifier(target_identifier: String) -> void:
	_ensure_built()
	var found_position := _option_identifiers.find(target_identifier)
	if found_position >= 0:
		_option_button.select(found_position)

## 获取当前选中项的语义标识
func get_selected_identifier() -> String:
	if _option_button == null or _option_button.selected < 0 or _option_button.selected >= _option_identifiers.size():
		return ""
	return _option_identifiers[_option_button.selected]

func _on_item_selected(option_position: int) -> void:
	UIAudioBridge.get_instance().play_click()
	var identifier_text := _option_identifiers[option_position] if option_position >= 0 and option_position < _option_identifiers.size() else ""
	option_selected_identifier.emit(identifier_text, option_position)
