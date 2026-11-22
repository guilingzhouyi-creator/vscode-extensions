# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_component_style_helper.gd
# 架构定位: Shared StyleBox & Text Binding Helper for K* Components
# 依赖与触发: 上游: KTextInput, KDropdown, KToggle, KSliderField 等组件 | 下游: DesignTokens, UIIntermediary
# 职责说明: 单源构建并缓存基础表单/卡片/边框 StyleBoxFlat 与安全标签解析，消除组件间样式重复。
# 退出语义与设计依据: 样式缓存复用原则与零颜色字面量硬编码契约
# ==============================================================================

## KComponentStyleHelper：前端原子组件共享样式缓存与标签解析助手
class_name KComponentStyleHelper
extends RefCounted

static var _cached_boxes: Dictionary = {}

## 获取或创建带圆角与单边描边的缓存 StyleBoxFlat，避免控件实例重复分配
static func acquire_box(
	cache_key: String,
	fill_color: Color,
	border_color: Color,
	corner_radius: int = 4,
	border_width: int = 1
) -> StyleBoxFlat:
	if _cached_boxes.has(cache_key):
		return _cached_boxes[cache_key] as StyleBoxFlat
	var style_box := StyleBoxFlat.new()
	style_box.bg_color = fill_color
	style_box.border_color = border_color
	style_box.set_corner_radius_all(corner_radius)
	style_box.set_border_width_all(border_width)
	style_box.content_margin_left = float(DesignTokens.SPACING_SM)
	style_box.content_margin_right = float(DesignTokens.SPACING_SM)
	style_box.content_margin_top = float(DesignTokens.SPACING_XS)
	style_box.content_margin_bottom = float(DesignTokens.SPACING_XS)
	_cached_boxes[cache_key] = style_box
	return style_box

## 清理静态缓存供测试隔离复位使用
static func clear_cache() -> void:
	_cached_boxes.clear()

## 创建标准样式标题标签或说明标签并绑定 i18n 键
static func create_styled_label(
	text_key: String = "",
	font_size: int = DesignTokens.FONT_SIZE_BODY,
	font_color: Color = DesignTokens.COLOR_TEXT_DEFAULT
) -> Label:
	var label_node := Label.new()
	label_node.add_theme_font_size_override("font_size", font_size)
	label_node.add_theme_color_override("font_color", font_color)
	if not text_key.is_empty():
		UIIntermediary.resolve(label_node, text_key)
	return label_node

## 解析可选文本键（i18n 键优先，非键文本或空串安全注入）
static func resolve_optional_label(label_node: Label, text_or_key: String) -> void:
	if label_node == null or not is_instance_valid(label_node):
		return
	if text_or_key.is_empty():
		label_node.text = ""
		return
	if text_or_key.begins_with("ui.") or text_or_key.begins_with("errors."):
		UIIntermediary.resolve(label_node, text_or_key)
	else:
		label_node.text = text_or_key

## 创建标准全屏视图背景与纵向主内容列容器，消除多页面壳层重复构建
static func create_screen_shell(host_screen: Control, separation: int = DesignTokens.SPACING_SM) -> VBoxContainer:
	var background := ColorRect.new()
	background.color = DesignTokens.COLOR_BG_DEFAULT
	background.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	host_screen.add_child(background)

	var margin_box := MarginContainer.new()
	margin_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	host_screen.add_child(margin_box)

	var main_column := VBoxContainer.new()
	main_column.add_theme_constant_override("separation", separation)
	margin_box.add_child(main_column)
	return main_column

## 创建居中的卡片式页面壳层并返回内部纵向排版容器
static func create_centered_card_shell(
	host_screen: Control,
	card_size: Vector2,
	cache_key: String,
	border_color: Color,
	separation: int = DesignTokens.SPACING_MD
) -> VBoxContainer:
	var background := ColorRect.new()
	background.color = DesignTokens.COLOR_BG_DEFAULT
	background.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	host_screen.add_child(background)

	var center_box := CenterContainer.new()
	center_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	host_screen.add_child(center_box)

	var card_panel := PanelContainer.new()
	card_panel.custom_minimum_size = card_size
	card_panel.add_theme_stylebox_override("panel", acquire_box(cache_key, DesignTokens.COLOR_SURFACE_PANEL, border_color, 8, 2))
	center_box.add_child(card_panel)

	var column_box := VBoxContainer.new()
	column_box.add_theme_constant_override("separation", separation)
	card_panel.add_child(column_box)
	return column_box

## 创建标准模态弹窗面板壳层并返回内部纵向布局容器
static func create_modal_shell(
	host_control: Control,
	minimum_size: Vector2,
	cache_key: String,
	border_color: Color,
	separation: int = DesignTokens.SPACING_SM
) -> VBoxContainer:
	host_control.custom_minimum_size = minimum_size
	var panel := PanelContainer.new()
	panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	panel.add_theme_stylebox_override("panel", acquire_box(cache_key, DesignTokens.COLOR_SURFACE_PANEL, border_color, 8, 2))
	host_control.add_child(panel)

	var column_box := VBoxContainer.new()
	column_box.add_theme_constant_override("separation", separation)
	panel.add_child(column_box)
	return column_box
