# ==============================================================================
# 模块归属: Frontend / Presentation
# 文件路径: res://frontend/presentation/common/tutorial_overlay.gd
# 架构定位: Config-Driven Step-by-Step Onboarding & Help Overlay
# 依赖与触发: 上游: AppRoot / MainHUDView 新手引导入口 | 下游: GameConfig (frontend.ui/tutorial_steps),
# KComponentStyleHelper, DesignTokens
# 职责说明: 按配置展示分步新手操作提示与快捷键速查卡片，纯UI步进展示不修改游戏世界状态。
# 退出语义与设计依据: 配置驱动只读呈现与析构对称解绑契约
# ==============================================================================

## TutorialOverlay：配置驱动的新手引导与操作说明覆层
class_name TutorialOverlay
extends Control

signal tutorial_completed(completed_all: bool)

const CARD_WIDTH: int = 500
const CARD_HEIGHT: int = 260

var _backdrop: ColorRect = null
var _card_panel: PanelContainer = null
var _title_label: Label = null
var _body_label: Label = null
var _step_label: Label = null
var _next_button: Button = null
var _skip_button: Button = null
var _steps: Array = []
var _step_position: int = 0

func _ready() -> void:
	visible = false
	mouse_filter = Control.MOUSE_FILTER_STOP
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_ensure_built()

func _exit_tree() -> void:
	if _next_button != null and is_instance_valid(_next_button) and _next_button.pressed.is_connected(_on_next_pressed):
		_next_button.pressed.disconnect(_on_next_pressed)
	if _skip_button != null and is_instance_valid(_skip_button) and _skip_button.pressed.is_connected(_on_skip_pressed):
		_skip_button.pressed.disconnect(_on_skip_pressed)

func _ensure_built() -> void:
	if _card_panel != null:
		return
	_backdrop = ColorRect.new()
	_backdrop.color = DesignTokens.COLOR_OVERLAY_DIM
	_backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(_backdrop)

	var center_box := CenterContainer.new()
	center_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(center_box)

	_card_panel = PanelContainer.new()
	_card_panel.custom_minimum_size = Vector2(CARD_WIDTH, CARD_HEIGHT)
	_card_panel.add_theme_stylebox_override(
		"panel",
		KComponentStyleHelper.acquire_box("k_tutorial_card", DesignTokens.COLOR_SURFACE_PANEL, DesignTokens.COLOR_ACCENT_DEFAULT, 8, 2)
	)
	center_box.add_child(_card_panel)

	var column_box := VBoxContainer.new()
	column_box.add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	_card_panel.add_child(column_box)

	_title_label = KComponentStyleHelper.create_styled_label("ui.tutorial.title", DesignTokens.FONT_SIZE_TITLE_MD, DesignTokens.COLOR_ACCENT_GOLD)
	column_box.add_child(_title_label)

	_body_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	_body_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_body_label.size_flags_vertical = Control.SIZE_EXPAND_FILL
	column_box.add_child(_body_label)

	_step_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_TEXT_SECONDARY)
	column_box.add_child(_step_label)

	var button_row := HBoxContainer.new()
	button_row.alignment = BoxContainer.ALIGNMENT_END
	button_row.add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	column_box.add_child(button_row)

	_skip_button = Button.new()
	UIIntermediary.resolve(_skip_button, "ui.tutorial.skip")
	_skip_button.pressed.connect(_on_skip_pressed)
	button_row.add_child(_skip_button)

	_next_button = Button.new()
	UIIntermediary.resolve(_next_button, "ui.tutorial.next")
	_next_button.pressed.connect(_on_next_pressed)
	button_row.add_child(_next_button)

## 载入配置表或外部步骤列表并启动指引展示
func start_tutorial(custom_steps: Array = []) -> void:
	_ensure_built()
	if not custom_steps.is_empty():
		_steps = custom_steps.duplicate(true)
	else:
		_steps = GameConfig.get_array("frontend.ui", "tutorial_steps", []).duplicate(true)
	if _steps.is_empty():
		_steps = [
			{"title_key": "ui.tutorial.step1_title", "body_key": "ui.tutorial.step1_body"},
			{"title_key": "ui.tutorial.step2_title", "body_key": "ui.tutorial.step2_body"},
			{"title_key": "ui.tutorial.step3_title", "body_key": "ui.tutorial.step3_body"}
		]
	_step_position = 0
	visible = true
	_render_current_step()

func _render_current_step() -> void:
	if _step_position < 0 or _step_position >= _steps.size():
		visible = false
		tutorial_completed.emit(true)
		return
	var step_entry: Dictionary = _steps[_step_position] as Dictionary
	KComponentStyleHelper.resolve_optional_label(_title_label, str(step_entry.get("title_key", "ui.tutorial.title")))
	KComponentStyleHelper.resolve_optional_label(_body_label, str(step_entry.get("body_key", "")))
	_step_label.text = "%d / %d" % [_step_position + 1, _steps.size()]
	var is_last := (_step_position == _steps.size() - 1)
	UIIntermediary.resolve(_next_button, "ui.tutorial.finish" if is_last else "ui.tutorial.next")

func _on_next_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	_step_position += 1
	_render_current_step()

func _on_skip_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	visible = false
	tutorial_completed.emit(false)
