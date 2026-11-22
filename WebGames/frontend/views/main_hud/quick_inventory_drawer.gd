# ==============================================================================
# 模块归属: 前端主界面视图域 (Frontend · QuickInventoryDrawer)
# 文件路径: res://frontend/views/main_hud/quick_inventory_drawer.gd
# 架构定位: BaseScreen Drawer Panel / Equipment & Backpack Quick Drawer
# 依赖与触发: 上游: MainHUDSubpanels via DrawerManager | 下游: KPaperDoll, KItemSlot, KTooltipCard,
# ContextMenuManager, ServiceLocator.character()/snapshot_data()
# 职责说明: 在 DrawerManager 右侧抽屉展示身上 9 槽位装备与背包格，支持右键上下文菜单与对比展示。
# 退出语义与设计依据: 表现层零物品变更计算与抽屉互斥安全关闭原则
# ==============================================================================

## QuickInventoryDrawer：复用 KPaperDoll 与 ContextMenuManager 的快捷背包抽屉视图
class_name QuickInventoryDrawer
extends BaseScreen

const KPaperDollClass = preload("res://frontend/components/k_paper_doll.gd")
const KItemSlotClass = preload("res://frontend/components/k_item_slot.gd")
const KTooltipCardClass = preload("res://frontend/components/k_tooltip_card.gd")
const DRAWER_WIDTH: int = 440

var _paper_doll: KPaperDoll = null
var _bag_grid: GridContainer = null
var _compare_card: KTooltipCard = null
var _close_button: Button = null
var _open_full_button: Button = null
var _bag_slots: Array[KItemSlot] = []
var _bag_slot_pool: Array[KItemSlot] = []

func _ready() -> void:
	custom_minimum_size = Vector2(DRAWER_WIDTH, 0)
	_ensure_built()

func _exit_tree() -> void:
	_recycle_bag_slots()
	for pooled_slot in _bag_slot_pool:
		if pooled_slot != null and is_instance_valid(pooled_slot):
			if pooled_slot.slot_clicked.is_connected(_on_bag_slot_clicked):
				pooled_slot.slot_clicked.disconnect(_on_bag_slot_clicked)
			if pooled_slot.slot_right_clicked.is_connected(_on_bag_slot_right_clicked):
				pooled_slot.slot_right_clicked.disconnect(_on_bag_slot_right_clicked)
			if not pooled_slot.is_inside_tree():
				pooled_slot.free()
	_bag_slot_pool.clear()

func _ensure_built() -> void:
	if _paper_doll != null:
		return
	var panel_container := PanelContainer.new()
	panel_container.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	panel_container.add_theme_stylebox_override(
		"panel",
		KComponentStyleHelper.acquire_box("k_quick_inventory_drawer", DesignTokens.COLOR_SURFACE_PANEL, DesignTokens.COLOR_PRIMARY, 0, 2)
	)
	add_child(panel_container)

	var main_column := VBoxContainer.new()
	main_column.add_theme_constant_override("separation", DesignTokens.SPACING_SM)
	panel_container.add_child(main_column)

	var header_row := HBoxContainer.new()
	main_column.add_child(header_row)
	var title_label := KComponentStyleHelper.create_styled_label("ui.fe02.menu.inventory", DesignTokens.FONT_SIZE_TITLE_MD, DesignTokens.COLOR_ACCENT_GOLD)
	title_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header_row.add_child(title_label)

	_open_full_button = Button.new()
	UIIntermediary.resolve(_open_full_button, "ui.inventory.open_full")
	connect_managed(_open_full_button.pressed, _on_open_full_pressed)
	header_row.add_child(_open_full_button)

	_close_button = Button.new()
	UIIntermediary.resolve(_close_button, "ui.common.close")
	connect_managed(_close_button.pressed, _on_close_pressed)
	header_row.add_child(_close_button)

	_paper_doll = KPaperDollClass.new()
	connect_managed(_paper_doll.equip_slot_selected, _on_equip_slot_selected)
	main_column.add_child(_paper_doll)

	var scroll_container := ScrollContainer.new()
	scroll_container.size_flags_vertical = Control.SIZE_EXPAND_FILL
	main_column.add_child(scroll_container)

	_bag_grid = GridContainer.new()
	_bag_grid.columns = 6
	_bag_grid.add_theme_constant_override("h_separation", DesignTokens.SPACING_XS)
	_bag_grid.add_theme_constant_override("v_separation", DesignTokens.SPACING_XS)
	scroll_container.add_child(_bag_grid)

	_compare_card = KTooltipCardClass.new()
	main_column.add_child(_compare_card)

## 向后端快照源刷新穿戴与背包状态，纯渲染注入抽屉视图
func refresh_from_backend() -> void:
	_ensure_built()
	var character_snapshot := ServiceLocator.get_instance().snapshot_data().load_snapshot("character")
	apply_snapshot(character_snapshot)

func _render_from_snapshot() -> void:
	_ensure_built()
	var equipped_slots: Variant = snapshot.get("equipped_slots", {})
	if equipped_slots is Dictionary:
		_paper_doll.apply_equipped_slots(equipped_slots as Dictionary)
	_recycle_bag_slots()

	var inventory_items: Variant = snapshot.get("inventory_items", [])
	if inventory_items is Array:
		for raw_item in (inventory_items as Array):
			if not (raw_item is Dictionary):
				continue
			var item_map := raw_item as Dictionary
			var slot_control := _acquire_bag_slot()
			slot_control.item_id = str(item_map.get("item_id", item_map.get("id", "")))
			slot_control.item_name = str(item_map.get("name", slot_control.item_id))
			slot_control.item_name_key = str(item_map.get("name_key", ""))
			slot_control.rarity_level = int(item_map.get("rarity", 1))
			slot_control.count = int(item_map.get("quantity", item_map.get("count", 1)))
			_bag_grid.add_child(slot_control)
			_bag_slots.append(slot_control)

func _acquire_bag_slot() -> KItemSlot:
	while not _bag_slot_pool.is_empty():
		var reused: KItemSlot = _bag_slot_pool.pop_back() as KItemSlot
		if reused != null and is_instance_valid(reused):
			reused.reset_state()
			return reused
	var created_slot := KItemSlotClass.new()
	created_slot.slot_clicked.connect(_on_bag_slot_clicked)
	created_slot.slot_right_clicked.connect(_on_bag_slot_right_clicked)
	return created_slot

func _recycle_bag_slots() -> void:
	for slot_control in _bag_slots:
		if slot_control != null and is_instance_valid(slot_control):
			if _bag_grid != null and slot_control.get_parent() == _bag_grid:
				_bag_grid.remove_child(slot_control)
			slot_control.reset_state()
			_bag_slot_pool.append(slot_control)
	_bag_slots.clear()

func _on_equip_slot_selected(slot_name: String, item_identifier: String) -> void:
	_compare_card.apply_snapshot({
		"title": item_identifier if not item_identifier.is_empty() else slot_name,
		"subtitle": slot_name,
		"lines": [UIIntermediary.text("ui.inventory.equipped_hint")]
	})

func _on_bag_slot_clicked(item_identifier: String) -> void:
	_compare_card.apply_snapshot({
		"title": item_identifier,
		"subtitle": UIIntermediary.text("ui.fe02.menu.inventory"),
		"lines": [UIIntermediary.text("ui.inventory.select_hint")]
	})

func _on_bag_slot_right_clicked(item_identifier: String) -> void:
	var menu_position := get_global_mouse_position()
	ContextMenuManager.get_instance().show_menu(menu_position, [
		{"label": UIIntermediary.text("ui.inventory.action_inspect"), "callback": func() -> void: _on_bag_slot_clicked(item_identifier)},
		{"label": UIIntermediary.text("ui.inventory.action_open_full"), "callback": _on_open_full_pressed}
	])

func _on_open_full_pressed() -> void:
	DrawerManager.get_instance().close_drawer(self)
	NavManager.get_instance().push_screen("character_progression")

func _on_close_pressed() -> void:
	DrawerManager.get_instance().close_drawer(self)
