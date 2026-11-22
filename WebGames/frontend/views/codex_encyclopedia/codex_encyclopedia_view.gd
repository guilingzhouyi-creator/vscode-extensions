# ==============================================================================
# 模块归属: 前端统一图鉴百科视图域 (Frontend · CodexEncyclopediaView)
# 文件路径: res://frontend/views/codex_encyclopedia/codex_encyclopedia_view.gd
# 架构定位: BaseScreen 视图控制器；复用高耦合组件库呈现跨物品/魔导/怪物统一图鉴
# 依赖与触发: 上游: MainHUDView 导航 | 下游: ServiceLocator.snapshot_data(), KSearchBar, KSortFilterBar,
# KPagination, KTooltipCard, KPageHeader
# 职责说明: 从后端只读快照渲染图鉴条目列表与详情卡，分页/检索条件只作展示过滤，不改动权威数据。
# 退出语义与设计依据: 高复用组件组合示范与表现层零计算契约
# ==============================================================================

## CodexEncyclopediaView：统一图鉴与收藏百科展示视图
class_name CodexEncyclopediaView
extends BaseScreen

const KPageHeaderClass = preload("res://frontend/components/k_page_header.gd")
const KSearchBarClass = preload("res://frontend/components/k_search_bar.gd")
const KSortFilterBarClass = preload("res://frontend/components/k_sort_filter_bar.gd")
const KPaginationClass = preload("res://frontend/components/k_pagination.gd")
const KTooltipCardClass = preload("res://frontend/components/k_tooltip_card.gd")
const PAGE_CAPACITY: int = 12

var _header: KPageHeader = null
var _search_bar: KSearchBar = null
var _sort_filter_bar: KSortFilterBar = null
var _entry_list: ItemList = null
var _detail_card: KTooltipCard = null
var _pagination: KPagination = null

var _all_entries: Array = []
var _filtered_entries: Array = []
var _search_keyword: String = ""
var _filter_category: String = "ALL"
var _current_page: int = 1

func _ready() -> void:
	_ensure_built()
	var loaded_snapshot := ServiceLocator.get_instance().snapshot_data().load_snapshot("economy")
	var items_source: Variant = loaded_snapshot.get("shop_items", [])
	if items_source is Array:
		apply_snapshot({"entries": items_source})
	UIIntermediary.adapt_view(self)

func _ensure_built() -> void:
	if _header != null:
		return
	var main_column := KComponentStyleHelper.create_screen_shell(self, DesignTokens.SPACING_SM)

	_header = KPageHeaderClass.new()
	_header.title_key = "ui.codex.title"
	_header.subtitle_key = "ui.codex.subtitle"
	connect_managed(_header.back_pressed, _on_back_pressed)
	main_column.add_child(_header)

	_search_bar = KSearchBarClass.new()
	connect_managed(_search_bar.search_changed, _on_search_changed)
	connect_managed(_search_bar.search_cleared, _on_search_cleared)
	main_column.add_child(_search_bar)

	_sort_filter_bar = KSortFilterBarClass.new()
	_sort_filter_bar.configure_choices(
		[
			{"id": "ALL", "label_key": "ui.codex.filter_all"},
			{"id": "ITEM", "label_key": "ui.codex.filter_item"},
			{"id": "MONSTER", "label_key": "ui.codex.filter_monster"},
			{"id": "GRIMOIRE", "label_key": "ui.codex.filter_grimoire"}
		],
		[
			{"id": "DEFAULT", "label_key": "ui.codex.sort_default"},
			{"id": "RARITY", "label_key": "ui.codex.sort_rarity"}
		]
	)
	connect_managed(_sort_filter_bar.query_changed, _on_query_changed)
	main_column.add_child(_sort_filter_bar)

	var split_row := HSplitContainer.new()
	split_row.size_flags_vertical = Control.SIZE_EXPAND_FILL
	main_column.add_child(split_row)

	_entry_list = ItemList.new()
	_entry_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	connect_managed(_entry_list.item_selected, _on_entry_selected)
	split_row.add_child(_entry_list)

	_detail_card = KTooltipCardClass.new()
	_detail_card.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	split_row.add_child(_detail_card)

	_pagination = KPaginationClass.new()
	connect_managed(_pagination.page_requested, _on_page_requested)
	main_column.add_child(_pagination)

func _render_from_snapshot() -> void:
	_ensure_built()
	var raw_entries: Variant = snapshot.get("entries", [])
	_all_entries = (raw_entries as Array).duplicate(true) if raw_entries is Array else []
	_current_page = 1
	_rebuild_filtered_view()

func _rebuild_filtered_view() -> void:
	_filtered_entries.clear()
	for raw_entry in _all_entries:
		if not (raw_entry is Dictionary):
			continue
		var entry_map := raw_entry as Dictionary
		var entry_category := str(entry_map.get("category", "ITEM")).to_upper()
		if _filter_category != "ALL" and entry_category != _filter_category:
			continue
		var display_name := str(entry_map.get("name", entry_map.get("id", "")))
		if not _search_keyword.is_empty() and not display_name.to_lower().contains(_search_keyword.to_lower()):
			continue
		_filtered_entries.append(entry_map)

	var total_pages := maxi(1, int(ceil(float(_filtered_entries.size()) / float(PAGE_CAPACITY))))
	_current_page = clampi(_current_page, 1, total_pages)
	_pagination.apply_page_state(_current_page, total_pages)

	_entry_list.clear()
	var start_offset := (_current_page - 1) * PAGE_CAPACITY
	var end_offset := mini(_filtered_entries.size(), start_offset + PAGE_CAPACITY)
	for entry_offset in range(start_offset, end_offset):
		var entry_map := _filtered_entries[entry_offset] as Dictionary
		var title_text := str(entry_map.get("name", entry_map.get("id", "")))
		if title_text.begins_with("ui."):
			title_text = UIIntermediary.text(title_text)
		_entry_list.add_item(title_text)

func _on_search_changed(keyword_text: String) -> void:
	_search_keyword = keyword_text
	_current_page = 1
	_rebuild_filtered_view()

func _on_search_cleared() -> void:
	_search_keyword = ""
	_current_page = 1
	_rebuild_filtered_view()

func _on_query_changed(filter_key: String, _sort_key: String) -> void:
	_filter_category = filter_key
	_current_page = 1
	_rebuild_filtered_view()

func _on_page_requested(target_page: int) -> void:
	_current_page = target_page
	_rebuild_filtered_view()

func _on_entry_selected(list_offset: int) -> void:
	var absolute_offset := (_current_page - 1) * PAGE_CAPACITY + list_offset
	if absolute_offset < 0 or absolute_offset >= _filtered_entries.size():
		return
	var entry_map := _filtered_entries[absolute_offset] as Dictionary
	_detail_card.apply_snapshot({
		"title": str(entry_map.get("name", entry_map.get("id", ""))),
		"subtitle": str(entry_map.get("category", "")),
		"rarity": int(entry_map.get("rarity", 1)),
		"lines": [str(entry_map.get("description", ""))]
	})

func _on_back_pressed() -> void:
	self.back()
