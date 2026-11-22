# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_tooltip_card.gd
# 架构定位: Rich Item & Skill Tooltip Card Component (KTooltipCard)
# 依赖与触发: 上游: TooltipManager, KPaperDoll, 背包对比抽屉 | 下游: KComponentStyleHelper, DesignTokens,
# UIIntermediary
# 职责说明: 渲染带稀有度色阶、词缀列表与后端预计算对比差值的只读悬停详情卡。
# 退出语义与设计依据: 纯快照呈现原则与零本地数值公式推演契约
# ==============================================================================

## KTooltipCard：支持稀有度色标与装备属性对比展示的富详情卡片组件
class_name KTooltipCard
extends PanelContainer

const CARD_MIN_WIDTH: int = 240

var _title_label: Label = null
var _subtitle_label: Label = null
var _body_rich_label: RichTextLabel = null
var _compare_label: Label = null

func _ready() -> void:
	_ensure_built()

func _ensure_built() -> void:
	if _title_label != null:
		return
	custom_minimum_size = Vector2(CARD_MIN_WIDTH, 0)
	add_theme_stylebox_override(
		"panel",
		KComponentStyleHelper.acquire_box("k_tooltip_card_panel", DesignTokens.COLOR_SURFACE_PANEL, DesignTokens.COLOR_BORDER_DEFAULT)
	)
	var content_column := VBoxContainer.new()
	content_column.add_theme_constant_override("separation", DesignTokens.SPACING_XS)
	add_child(content_column)

	_title_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_TITLE_SM, DesignTokens.COLOR_ACCENT_GOLD)
	content_column.add_child(_title_label)

	_subtitle_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_TEXT_SECONDARY)
	content_column.add_child(_subtitle_label)

	_body_rich_label = RichTextLabel.new()
	_body_rich_label.fit_content = true
	_body_rich_label.bbcode_enabled = true
	_body_rich_label.scroll_active = false
	content_column.add_child(_body_rich_label)

	_compare_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_SUCCESS_DEFAULT)
	_compare_label.visible = false
	content_column.add_child(_compare_label)

## 注入物品/技能详情快照或对比快照（只读呈现，零属性计算）
func apply_snapshot(card_snapshot: Dictionary) -> void:
	_ensure_built()
	var title_key := str(card_snapshot.get("title_key", card_snapshot.get("title", "")))
	KComponentStyleHelper.resolve_optional_label(_title_label, title_key)
	var rarity_level := int(card_snapshot.get("rarity", 1))
	_title_label.add_theme_color_override("font_color", _rarity_color(rarity_level))

	var subtitle_key := str(card_snapshot.get("subtitle_key", card_snapshot.get("subtitle", "")))
	_subtitle_label.visible = not subtitle_key.is_empty()
	KComponentStyleHelper.resolve_optional_label(_subtitle_label, subtitle_key)

	var lines: Variant = card_snapshot.get("lines", [])
	var formatted_lines: Array[String] = []
	if lines is Array:
		for line_entry in (lines as Array):
			formatted_lines.append(str(line_entry))
	_body_rich_label.text = "\n".join(formatted_lines)

	var compare_summary := str(card_snapshot.get("compare_summary", ""))
	_compare_label.visible = not compare_summary.is_empty()
	_compare_label.text = compare_summary

func _rarity_color(rarity_level: int) -> Color:
	match rarity_level:
		2:
			return DesignTokens.COLOR_QUALITY_UNCOMMON
		3:
			return DesignTokens.COLOR_QUALITY_RARE
		4:
			return DesignTokens.COLOR_QUALITY_EPIC
		5:
			return DesignTokens.COLOR_QUALITY_LEGENDARY
		_:
			return DesignTokens.COLOR_QUALITY_COMMON
