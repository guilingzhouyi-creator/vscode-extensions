# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_sort_filter_bar.gd
# 架构定位: Reusable Filter Tags & Sort Query Emitter (KSortFilterBar)
# 依赖与触发: 上游: 背包/商店/图鉴/任务/邮箱等列表视图 | 下游: KDropdown, DesignTokens, UIAudioBridge, UIIntermediary
# 职责说明: 收集筛选分类与排序选项变更并向上游发射标准化查询字典，不在组件内对业务集合重排。
# 退出语义与设计依据: 表现层零业务数据排序契约与析构信号对称清理原则
# ==============================================================================

## KSortFilterBar：支持分类标签与排序方式选择的纯查询派发组件
class_name KSortFilterBar
extends HBoxContainer

const KDropdownClass = preload("res://frontend/components/k_dropdown.gd")

signal query_changed(filter_key: String, sort_key: String)

var _filter_dropdown: KDropdown = null
var _sort_dropdown: KDropdown = null
var _current_filter: String = "ALL"
var _current_sort: String = "DEFAULT"

func _ready() -> void:
	_ensure_built()

func _exit_tree() -> void:
	if _filter_dropdown != null and is_instance_valid(_filter_dropdown) and _filter_dropdown.option_selected_identifier.is_connected(_on_filter_selected):
		_filter_dropdown.option_selected_identifier.disconnect(_on_filter_selected)
	if _sort_dropdown != null and is_instance_valid(_sort_dropdown) and _sort_dropdown.option_selected_identifier.is_connected(_on_sort_selected):
		_sort_dropdown.option_selected_identifier.disconnect(_on_sort_selected)

func _ensure_built() -> void:
	if _filter_dropdown != null:
		return
	add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	_filter_dropdown = KDropdownClass.new()
	_filter_dropdown.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_filter_dropdown.option_selected_identifier.connect(_on_filter_selected)
	add_child(_filter_dropdown)

	_sort_dropdown = KDropdownClass.new()
	_sort_dropdown.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_sort_dropdown.option_selected_identifier.connect(_on_sort_selected)
	add_child(_sort_dropdown)

## 配置可筛选分类列表与可选排序列表
func configure_choices(filter_options: Array, sort_options: Array) -> void:
	_ensure_built()
	_filter_dropdown.apply_props({"label_key": "ui.common.filter", "payload": {"options": filter_options}})
	_sort_dropdown.apply_props({"label_key": "ui.common.sort", "payload": {"options": sort_options}})
	if not filter_options.is_empty():
		_current_filter = _filter_dropdown.get_selected_identifier()
	if not sort_options.is_empty():
		_current_sort = _sort_dropdown.get_selected_identifier()

## 获取当前查询条件字典
func get_current_query() -> Dictionary:
	return {"filter_key": _current_filter, "sort_key": _current_sort}

func _on_filter_selected(option_identifier: String, _position: int) -> void:
	_current_filter = option_identifier
	query_changed.emit(_current_filter, _current_sort)

func _on_sort_selected(option_identifier: String, _position: int) -> void:
	_current_sort = option_identifier
	query_changed.emit(_current_filter, _current_sort)
