# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_skill_slot.gd
# 架构定位: Pooled Skill Slot HUD Component (KSkillSlot)
# 依赖与触发: 上游: MainHUDView 快捷栏, CombatView 技能栏 | 下游: SkillSlotSnapshot, DesignTokens, UIAudioBridge
# 职责说明: 展示技能名/消耗/快捷键角标与纯视觉冷却进度条，仅作呈现插值，不裁决真实冷却。
# 退出语义与设计依据: 对象池 reset_state() 清态复用契约与热路径零堆分配原则
# ==============================================================================

## KSkillSlot：支持冷却视觉插值、资源置灰与池化复用的技能快捷槽组件
class_name KSkillSlot
extends Button

signal slot_triggered(slot_index: int, skill_identifier: String)

const COOLDOWN_DIVISOR: float = 1000.0
const SLOT_MIN_SIDE: int = 56

var slot_index: int = 0
var skill_identifier: String = ""
var _hotkey_label: Label = null
var _cost_label: Label = null
var _cooldown_bar: ProgressBar = null
var _cooldown_text_label: Label = null
var _remaining_msec: int = 0
var _total_msec: int = 0

func _ready() -> void:
	_ensure_built()
	pressed.connect(_on_slot_pressed)

func _exit_tree() -> void:
	if pressed.is_connected(_on_slot_pressed):
		pressed.disconnect(_on_slot_pressed)

func _ensure_built() -> void:
	if _cooldown_bar != null:
		return
	if custom_minimum_size == Vector2.ZERO:
		custom_minimum_size = Vector2(SLOT_MIN_SIDE, SLOT_MIN_SIDE)
	_hotkey_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_ACCENT_GOLD)
	_hotkey_label.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	_hotkey_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_hotkey_label)

	_cost_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_ACCENT_DEFAULT)
	_cost_label.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_RIGHT)
	_cost_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_cost_label)

	_cooldown_bar = ProgressBar.new()
	_cooldown_bar.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_WIDE)
	_cooldown_bar.show_percentage = false
	_cooldown_bar.max_value = 1.0
	_cooldown_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_cooldown_bar.visible = false
	add_child(_cooldown_bar)

	_cooldown_text_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_TEXT_PRIMARY)
	_cooldown_text_label.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	_cooldown_text_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_cooldown_text_label.visible = false
	add_child(_cooldown_text_label)

## 注入权威技能槽快照刷新视觉表现
func apply_snapshot(slot_snapshot: Dictionary) -> void:
	_ensure_built()
	var parsed := SkillSlotSnapshot.from_dictionary(slot_snapshot)
	slot_index = parsed.slot_index
	skill_identifier = parsed.skill_identifier
	_remaining_msec = parsed.cooldown_remaining_msec
	_total_msec = parsed.cooldown_total_msec
	text = UIIntermediary.text(parsed.skill_name_key) if not parsed.skill_name_key.is_empty() else parsed.skill_identifier
	_hotkey_label.text = parsed.hotkey_label if not parsed.hotkey_label.is_empty() else str(slot_index)
	_cost_label.text = parsed.cost_label
	disabled = not parsed.is_usable
	_refresh_cooldown_overlay()

## 仅做本地纯视觉冷却条插值步进（真实能否施放仍完全由后端判定）
func tick_visual_cooldown(delta_seconds: float) -> void:
	if _remaining_msec <= 0:
		return
	var decrement_msec := maxi(0, int(round(delta_seconds * COOLDOWN_DIVISOR)))
	_remaining_msec = maxi(0, _remaining_msec - decrement_msec)
	_refresh_cooldown_overlay()

## 对象池归还前清态复位
func reset_state() -> void:
	slot_index = 0
	skill_identifier = ""
	_remaining_msec = 0
	_total_msec = 0
	text = ""
	disabled = false
	if _hotkey_label != null:
		_hotkey_label.text = ""
	if _cost_label != null:
		_cost_label.text = ""
	_refresh_cooldown_overlay()

func _refresh_cooldown_overlay() -> void:
	if _cooldown_bar == null or _cooldown_text_label == null:
		return
	var in_cooldown := _remaining_msec > 0
	_cooldown_bar.visible = in_cooldown
	_cooldown_text_label.visible = in_cooldown
	if in_cooldown:
		var total_safe := maxf(1.0, float(_total_msec))
		_cooldown_bar.value = clampf(float(_remaining_msec) / total_safe, 0.0, 1.0)
		_cooldown_text_label.text = "%.1fs" % (float(_remaining_msec) / COOLDOWN_DIVISOR)

func _on_slot_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	slot_triggered.emit(slot_index, skill_identifier)
