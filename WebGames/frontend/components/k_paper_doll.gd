# ==============================================================================
# 模块归属: 前端通用组件层 (Frontend · Reusable UI Components)
# 文件路径: res://frontend/components/k_paper_doll.gd
# 架构定位: Reusable 9-Slot Equipment PaperDoll Component (KPaperDoll)
# 依赖与触发: 上游: 角色养成/快捷背包抽屉 | 下游: KItemSlot, DesignTokens, UIIntermediary
# 职责说明: 以 3x3 槽位网格拓扑呈现在身上的 9 件装备并提供统一左键/右键转发信号。
# 退出语义与设计依据: 复用 KItemSlot 原子槽位与对称信号退订契约
# ==============================================================================

## KPaperDoll：复用 KItemSlot 的角色九槽位装备拓扑组件
class_name KPaperDoll
extends GridContainer

const KItemSlotClass = preload("res://frontend/components/k_item_slot.gd")

signal equip_slot_selected(slot_name: String, item_identifier: String)
signal equip_slot_context_requested(slot_name: String, item_identifier: String)

const SLOT_ORDER: Array[String] = [
	"HEAD", "NECK", "MAIN_HAND",
	"CHEST", "OFF_HAND", "LEGS",
	"FEET", "RING_L", "RING_R"
]

var _slot_nodes: Dictionary = {}

func _ready() -> void:
	columns = 3
	add_theme_constant_override("h_separation", DesignTokens.SPACING_SM)
	add_theme_constant_override("v_separation", DesignTokens.SPACING_SM)
	_ensure_slots()

func _exit_tree() -> void:
	for slot_key in _slot_nodes.keys():
		var slot_control := _slot_nodes[slot_key] as KItemSlot
		if slot_control != null and is_instance_valid(slot_control):
			if slot_control.slot_clicked.is_connected(_on_child_slot_clicked):
				slot_control.slot_clicked.disconnect(_on_child_slot_clicked)
			if slot_control.slot_right_clicked.is_connected(_on_child_slot_right_clicked):
				slot_control.slot_right_clicked.disconnect(_on_child_slot_right_clicked)

func _ensure_slots() -> void:
	if not _slot_nodes.is_empty():
		return
	for slot_name in SLOT_ORDER:
		_mount_equip_slot(slot_name)

func _mount_equip_slot(slot_name: String) -> void:
	var slot_control := KItemSlotClass.new()
	slot_control.name = "PaperDoll_%s" % slot_name
	slot_control.caption = slot_name
	slot_control.slot_clicked.connect(_on_child_slot_clicked.bind(slot_name))
	slot_control.slot_right_clicked.connect(_on_child_slot_right_clicked.bind(slot_name))
	add_child(slot_control)
	_slot_nodes[slot_name] = slot_control

## 注入后端 equipped_slots 字典刷新 9 槽位穿戴显示
func apply_equipped_slots(equipped_slots: Dictionary) -> void:
	_ensure_slots()
	for slot_name in SLOT_ORDER:
		var slot_control: KItemSlot = _slot_nodes.get(slot_name) as KItemSlot
		if slot_control == null:
			continue
		slot_control.reset_state()
		slot_control.caption = slot_name
		var raw_entry: Variant = equipped_slots.get(slot_name, null)
		if raw_entry is Dictionary:
			var entry_map := raw_entry as Dictionary
			slot_control.item_id = str(entry_map.get("item_id", entry_map.get("id", "")))
			slot_control.item_name = str(entry_map.get("name", slot_control.item_id))
			slot_control.item_desc = str(entry_map.get("description", ""))
			slot_control.rarity_level = int(entry_map.get("rarity", 1))
			slot_control.count = 1
		elif raw_entry is String and not (raw_entry as String).is_empty():
			slot_control.item_id = str(raw_entry)
			slot_control.item_name = str(raw_entry)

## 高亮指定装备槽位
func set_selected_slot(target_slot_name: String) -> void:
	for slot_name in _slot_nodes.keys():
		var slot_control := _slot_nodes[slot_name] as KItemSlot
		if slot_control != null:
			slot_control.selected = (slot_name == target_slot_name)

func _on_child_slot_clicked(item_identifier: String, slot_name: String) -> void:
	set_selected_slot(slot_name)
	equip_slot_selected.emit(slot_name, item_identifier)

func _on_child_slot_right_clicked(item_identifier: String, slot_name: String) -> void:
	equip_slot_context_requested.emit(slot_name, item_identifier)
