# ==============================================================================
# 模块归属: 前端表现层模态弹窗 (Frontend · Presentation Modals)
# 文件路径: res://frontend/presentation/modals/k_reward_modal.gd
# 架构定位: BaseModal Subclass / Universal Reward Popup Modal
# 依赖与触发: 上游: 抽卡/任务/邮件领奖回执 | 下游: ModalManager, KItemSlot, KComponentStyleHelper, DesignTokens
# 职责说明: 继承 BaseModal 呈现后端返回的奖励物品与货币汇总，复用到所有得奖弹窗流。
# 退出语义与设计依据: 销毁前安全回收网格槽位与对称解绑信号
# ==============================================================================

## KRewardModal：复用 KItemSlot 网格展示奖励回执的通用模态弹窗
class_name KRewardModal
extends BaseModal

const KItemSlotClass = preload("res://frontend/components/k_item_slot.gd")
const MODAL_WIDTH: int = 480
const MODAL_HEIGHT: int = 300

var _column_box: VBoxContainer = null
var _title_label: Label = null
var _summary_label: Label = null
var _reward_grid: GridContainer = null
var _close_button: Button = null
var _slot_pool: Array[KItemSlot] = []
var _active_slots: Array[KItemSlot] = []

func _ready() -> void:
	_ensure_built()
	_refresh_rewards()

func _exit_tree() -> void:
	if _close_button != null and is_instance_valid(_close_button) and _close_button.pressed.is_connected(_on_close_pressed):
		_close_button.pressed.disconnect(_on_close_pressed)

func _notification(notification_type: int) -> void:
	if notification_type == NOTIFICATION_PREDELETE:
		for slot_control in _slot_pool:
			if slot_control != null and is_instance_valid(slot_control) and not slot_control.is_inside_tree():
				slot_control.free()
		_slot_pool.clear()
		_active_slots.clear()

func _ensure_built() -> void:
	if _column_box != null:
		return
	_column_box = KComponentStyleHelper.create_modal_shell(self, Vector2(MODAL_WIDTH, MODAL_HEIGHT), "k_modal_reward_surface", DesignTokens.COLOR_ACCENT_GOLD, DesignTokens.SPACING_SM)

	_title_label = KComponentStyleHelper.create_styled_label("ui.common.reward_title", DesignTokens.FONT_SIZE_TITLE_MD, DesignTokens.COLOR_ACCENT_GOLD)
	_title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_column_box.add_child(_title_label)

	_summary_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	_summary_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_column_box.add_child(_summary_label)

	var scroll_box := ScrollContainer.new()
	scroll_box.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_column_box.add_child(scroll_box)

	_reward_grid = GridContainer.new()
	_reward_grid.columns = 5
	_reward_grid.add_theme_constant_override("h_separation", DesignTokens.SPACING_SM)
	_reward_grid.add_theme_constant_override("v_separation", DesignTokens.SPACING_SM)
	scroll_box.add_child(_reward_grid)

	_close_button = Button.new()
	UIIntermediary.resolve(_close_button, "ui.common.dialog.ok")
	_close_button.pressed.connect(_on_close_pressed)
	_column_box.add_child(_close_button)

func _render_from_snapshot() -> void:
	_ensure_built()
	_refresh_rewards()

func _refresh_rewards() -> void:
	if _reward_grid == null:
		return
	for active_slot in _active_slots:
		if active_slot != null and is_instance_valid(active_slot):
			if active_slot.get_parent() == _reward_grid:
				_reward_grid.remove_child(active_slot)
			active_slot.reset_state()
			_slot_pool.append(active_slot)
	_active_slots.clear()

	var title_key := str(snapshot.get("title_key", "ui.common.reward_title"))
	KComponentStyleHelper.resolve_optional_label(_title_label, title_key)
	var summary_text := str(snapshot.get("summary_text", ""))
	_summary_label.text = summary_text
	_summary_label.visible = not summary_text.is_empty()

	var raw_rewards: Variant = snapshot.get("rewards", [])
	if raw_rewards is Array:
		for reward_entry in (raw_rewards as Array):
			if not (reward_entry is Dictionary):
				continue
			var entry_map := reward_entry as Dictionary
			var slot_control := _acquire_slot()
			slot_control.item_id = str(entry_map.get("item_id", entry_map.get("id", "")))
			slot_control.item_name = str(entry_map.get("name", slot_control.item_id))
			slot_control.item_name_key = str(entry_map.get("name_key", ""))
			slot_control.rarity_level = int(entry_map.get("rarity", 1))
			slot_control.count = int(entry_map.get("quantity", entry_map.get("count", 1)))
			_reward_grid.add_child(slot_control)
			_active_slots.append(slot_control)

func _acquire_slot() -> KItemSlot:
	while not _slot_pool.is_empty():
		var reused: KItemSlot = _slot_pool.pop_back() as KItemSlot
		if reused != null and is_instance_valid(reused):
			reused.reset_state()
			return reused
	return KItemSlotClass.new()

func _on_close_pressed() -> void:
	UIAudioBridge.get_instance().play_click()
	ModalManager.get_instance().close_modal(self)
	close_modal({"acknowledged": true})
