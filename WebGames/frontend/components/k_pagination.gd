# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_pagination.gd
# 架构定位: Reusable List Pagination Controls (KPagination)
# 依赖与触发: 上游: 列表型视图与图鉴百科 | 下游: KComponentStyleHelper, DesignTokens, UIAudioBridge, UIIntermediary
# 职责说明: 呈现后端返回的总页数与当前页码，并仅发射翻页请求信号。
# 退出语义与设计依据: 表现层零数据源切片重算契约与信号对称清理原则
# ==============================================================================

## KPagination：通用分页导航栏组件
class_name KPagination
extends HBoxContainer

signal page_requested(target_page: int)

var _previous_button: Button = null
var _page_label: Label = null
var _next_button: Button = null
var _current_page: int = 1
var _total_pages: int = 1

func _ready() -> void:
	_ensure_built()
	_refresh_visual()

func _exit_tree() -> void:
	if _previous_button != null and is_instance_valid(_previous_button) and _previous_button.pressed.is_connected(_on_previous_pressed):
		_previous_button.pressed.disconnect(_on_previous_pressed)
	if _next_button != null and is_instance_valid(_next_button) and _next_button.pressed.is_connected(_on_next_pressed):
		_next_button.pressed.disconnect(_on_next_pressed)

func _ensure_built() -> void:
	if _page_label != null:
		return
	alignment = BoxContainer.ALIGNMENT_CENTER
	add_theme_constant_override("separation", DesignTokens.SPACING_SM)

	_previous_button = Button.new()
	UIIntermediary.resolve(_previous_button, "ui.common.prev_page")
	_previous_button.pressed.connect(_on_previous_pressed)
	add_child(_previous_button)

	_page_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	add_child(_page_label)

	_next_button = Button.new()
	UIIntermediary.resolve(_next_button, "ui.common.next_page")
	_next_button.pressed.connect(_on_next_pressed)
	add_child(_next_button)

## 从后端分页快照同步当前页与总页数显示
func apply_page_state(current_page_number: int, total_pages_count: int) -> void:
	_ensure_built()
	_total_pages = maxi(1, total_pages_count)
	_current_page = clampi(current_page_number, 1, _total_pages)
	_refresh_visual()

func _refresh_visual() -> void:
	if _page_label == null:
		return
	_page_label.text = "%d / %d" % [_current_page, _total_pages]
	_previous_button.disabled = (_current_page <= 1)
	_next_button.disabled = (_current_page >= _total_pages)

func _on_previous_pressed() -> void:
	if _current_page <= 1:
		return
	UIAudioBridge.get_instance().play_click()
	page_requested.emit(_current_page - 1)

func _on_next_pressed() -> void:
	if _current_page >= _total_pages:
		return
	UIAudioBridge.get_instance().play_click()
	page_requested.emit(_current_page + 1)
