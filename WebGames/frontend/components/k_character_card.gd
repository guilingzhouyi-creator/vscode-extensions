# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_character_card.gd
# 架构定位: Reusable Character Summary Card Component (KCharacterCard)
# 依赖与触发: 上游: 账号首页/选角/联机大厅队伍列表 | 下游: KComponentStyleHelper, DesignTokens, UIAudioBridge,
# UIIntermediary
# 职责说明: 展示角色槽位名称、等级、起源与在线/可用状态卡片并上报点击选中信号。
# 退出语义与设计依据: 高复用摘要卡片契约与样式缓存复用原则
# ==============================================================================

## KCharacterCard：用于角色槽位、队友卡片与目标信息卡的可复用角色摘要组件
class_name KCharacterCard
extends PanelContainer

signal card_selected(character_identifier: String)

var character_identifier: String = ""
var _name_label: Label = null
var _meta_label: Label = null
var _select_button: Button = null
var _is_selected: bool = false

func _ready() -> void:
	_ensure_built()
	_refresh_border()

func _exit_tree() -> void:
	if _select_button != null and is_instance_valid(_select_button) and _select_button.pressed.is_connected(_on_card_pressed):
		_select_button.pressed.disconnect(_on_card_pressed)

func _ensure_built() -> void:
	if _select_button != null:
		return
	var row_container := HBoxContainer.new()
	row_container.add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	add_child(row_container)

	var text_column := VBoxContainer.new()
	text_column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row_container.add_child(text_column)

	_name_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_TITLE_SM, DesignTokens.COLOR_TEXT_PRIMARY)
	text_column.add_child(_name_label)

	_meta_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_TEXT_SECONDARY)
	text_column.add_child(_meta_label)

	_select_button = Button.new()
	UIIntermediary.resolve(_select_button, "ui.common.select")
	_select_button.pressed.connect(_on_card_pressed)
	row_container.add_child(_select_button)

## 注入角色摘要快照（id / name / level / origin_key / selected）
func apply_snapshot(card_snapshot: Dictionary) -> void:
	_ensure_built()
	character_identifier = str(card_snapshot.get("character_id", card_snapshot.get("slot_id", "")))
	var display_name := str(card_snapshot.get("character_name", card_snapshot.get("name", "")))
	_name_label.text = display_name if not display_name.is_empty() else UIIntermediary.text("ui.common.empty_slot")
	var level_number := int(card_snapshot.get("level", 1))
	var origin_key := str(card_snapshot.get("origin_key", card_snapshot.get("race_name", "")))
	var origin_text := UIIntermediary.text(origin_key) if origin_key.begins_with("ui.") else origin_key
	_meta_label.text = "Lv.%d %s" % [level_number, origin_text]
	set_selected(bool(card_snapshot.get("selected", false)))

## 更新选中态高亮边框
func set_selected(is_selected_state: bool) -> void:
	_is_selected = is_selected_state
	_refresh_border()

func _refresh_border() -> void:
	var border_color := DesignTokens.COLOR_ACCENT_GOLD if _is_selected else DesignTokens.COLOR_BORDER_DEFAULT
	var style_key := "k_char_card_selected" if _is_selected else "k_char_card_normal"
	add_theme_stylebox_override("panel", KComponentStyleHelper.acquire_box(style_key, DesignTokens.COLOR_SURFACE_CARD, border_color))

func _on_card_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	card_selected.emit(character_identifier)
