# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_buff_bar.gd
# 架构定位: Pooled Status Effects & Buffs Bar Component (KBuffBar)
# 依赖与触发: 上游: MainHUDView, CombatView | 下游: KComponentStyleHelper, DesignTokens, TooltipManager,
# UIIntermediary
# 职责说明: 使用预分配槽位池渲染后端下发的增益/减益状态标签与剩余回合/时长，零每帧堆分配。
# 退出语义与设计依据: 对象池复用零分配契约与析构对称释放原则
# ==============================================================================

## KBuffBar：基于对象池复用的角色增益与减益状态图标栏组件
class_name KBuffBar
extends HBoxContainer

const MAX_CHIP_POOL: int = 16

var _active_chips: Array[PanelContainer] = []
var _chip_pool: Array[PanelContainer] = []

func _ready() -> void:
	add_theme_constant_override("separation", DesignTokens.SPACING_XS)

func _notification(notification_type: int) -> void:
	if notification_type == NOTIFICATION_PREDELETE:
		for chip_panel in _chip_pool:
			if chip_panel != null and is_instance_valid(chip_panel) and not chip_panel.is_inside_tree():
				chip_panel.free()
		_chip_pool.clear()
		_active_chips.clear()

## 根据后端状态快照数组重建活跃 Buff/Debuff 展示标签（槽位对象池复用）
func apply_buffs(buff_entries: Array) -> void:
	reset_state()
	for buff_entry in buff_entries:
		if not (buff_entry is Dictionary):
			continue
		var entry_map := buff_entry as Dictionary
		var chip_panel := _acquire_chip()
		var is_harmful := bool(entry_map.get("is_debuff", false))
		var border_tint := DesignTokens.COLOR_DANGER_DEFAULT if is_harmful else DesignTokens.COLOR_SUCCESS_DEFAULT
		var box_key := "k_buff_debuff" if is_harmful else "k_buff_positive"
		chip_panel.add_theme_stylebox_override(
			"panel",
			KComponentStyleHelper.acquire_box(box_key, DesignTokens.COLOR_SURFACE_CARD, border_tint)
		)
		var chip_label := chip_panel.get_child(0) as Label
		var title_key := str(entry_map.get("name_key", entry_map.get("buff_id", "")))
		var display_title := UIIntermediary.text(title_key) if title_key.begins_with("ui.") else title_key
		var stacks_count := int(entry_map.get("stacks", 1))
		var remain_text := str(entry_map.get("remain_label", ""))
		chip_label.text = "%s x%d %s" % [display_title, stacks_count, remain_text] if stacks_count > 1 else ("%s %s" % [display_title, remain_text]).strip_edges()
		add_child(chip_panel)
		_active_chips.append(chip_panel)

## 返回当前处于显示态的状态标签数量
func get_active_count() -> int:
	return _active_chips.size()

## 清空全部状态显示并回收至对象池
func reset_state() -> void:
	for chip_panel in _active_chips:
		if chip_panel != null and is_instance_valid(chip_panel):
			if chip_panel.get_parent() == self:
				remove_child(chip_panel)
			if _chip_pool.size() < MAX_CHIP_POOL:
				_chip_pool.append(chip_panel)
			else:
				chip_panel.free()
	_active_chips.clear()

func _acquire_chip() -> PanelContainer:
	while not _chip_pool.is_empty():
		var reused: PanelContainer = _chip_pool.pop_back() as PanelContainer
		if reused != null and is_instance_valid(reused):
			return reused
	var chip_panel := PanelContainer.new()
	var chip_label := KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_CAPTION, DesignTokens.COLOR_TEXT_DEFAULT)
	chip_panel.add_child(chip_label)
	return chip_panel
