# ==============================================================================
# 模块归属: 前端战斗与死亡结算视图域 (Frontend · ResultSettlementView · RESULT)
# 文件路径: res://frontend/views/result_settlement/result_settlement_view.gd
# 架构定位: BaseScreen 视图控制器；承接 AppLifecycleFSM.RESULT 胜负/死亡与转生结算页
# 依赖与触发: 上游: CombatView, MainHUDView, NavManager | 下游: ResultSettlementSnapshot, KItemSlot, KButton
# 职责说明: 纯渲染后端结算/死亡惩罚/掉落奖励/转生选择结果，仅触发后端返回或重生导航请求。
# 退出语义与设计依据: 表现层零掉率与惩罚重算契约
# ==============================================================================

## ResultSettlementView：战斗胜负与角色死亡转生全局结算页
class_name ResultSettlementView
extends BaseScreen

const KButtonClass = preload("res://frontend/components/k_button.gd")
const KItemSlotClass = preload("res://frontend/components/k_item_slot.gd")

var _title_label: Label = null
var _summary_label: Label = null
var _rewards_summary_label: Label = null
var _penalties_label: Label = null
var _rewards_grid: GridContainer = null
var _continue_button: KButton = null
var _return_gateway_button: KButton = null

func _ready() -> void:
	_ensure_built()
	_render_from_snapshot()
	UIIntermediary.adapt_view(self)

func _ensure_built() -> void:
	if _title_label != null:
		return
	var main_column := KComponentStyleHelper.create_screen_shell(self, DesignTokens.SPACING_MD)

	_title_label = KComponentStyleHelper.create_styled_label("ui.result.title_victory", DesignTokens.FONT_SIZE_HEADLINE, DesignTokens.COLOR_ACCENT_GOLD)
	_title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	main_column.add_child(_title_label)

	_summary_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_TEXT_DEFAULT)
	_summary_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	main_column.add_child(_summary_label)

	_rewards_summary_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_TITLE_SM, DesignTokens.COLOR_SUCCESS_DEFAULT)
	_rewards_summary_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	main_column.add_child(_rewards_summary_label)

	_penalties_label = KComponentStyleHelper.create_styled_label("", DesignTokens.FONT_SIZE_BODY, DesignTokens.COLOR_DANGER_DEFAULT)
	_penalties_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_penalties_label.visible = false
	main_column.add_child(_penalties_label)

	var scroll_container := ScrollContainer.new()
	scroll_container.size_flags_vertical = Control.SIZE_EXPAND_FILL
	main_column.add_child(scroll_container)

	_rewards_grid = GridContainer.new()
	_rewards_grid.columns = 6
	_rewards_grid.add_theme_constant_override("h_separation", DesignTokens.SPACING_SM)
	_rewards_grid.add_theme_constant_override("v_separation", DesignTokens.SPACING_SM)
	scroll_container.add_child(_rewards_grid)

	var action_row := HBoxContainer.new()
	action_row.alignment = BoxContainer.ALIGNMENT_CENTER
	action_row.add_theme_constant_override("separation", DesignTokens.SPACING_MD)
	main_column.add_child(action_row)

	_continue_button = KButtonClass.new()
	UIIntermediary.resolve(_continue_button, "ui.result.return_hud")
	connect_managed(_continue_button.debounced_pressed, _on_continue_pressed)
	action_row.add_child(_continue_button)

	_return_gateway_button = KButtonClass.new()
	_return_gateway_button.variant = KButtonClass.StyleVariant.SECONDARY
	UIIntermediary.resolve(_return_gateway_button, "ui.esc.action.exit_gateway")
	connect_managed(_return_gateway_button.debounced_pressed, _on_return_gateway_pressed)
	action_row.add_child(_return_gateway_button)

## 进入结算页时注入权威结算快照
func on_screen_enter(screen_parameters: Dictionary = {}) -> void:
	super.on_screen_enter(screen_parameters)
	if not screen_parameters.is_empty():
		apply_snapshot(screen_parameters)

func _render_from_snapshot() -> void:
	_ensure_built()
	var parsed := ResultSettlementSnapshot.from_dictionary(snapshot)
	var default_title_key := "ui.result.title_victory"
	var title_color := DesignTokens.COLOR_ACCENT_GOLD
	if parsed.outcome_type == ResultSettlementSnapshot.OUTCOME_DEATH:
		default_title_key = "ui.result.title_death"
		title_color = DesignTokens.COLOR_DANGER_DEFAULT
	elif parsed.outcome_type == ResultSettlementSnapshot.OUTCOME_DEFEAT:
		default_title_key = "ui.result.title_defeat"
		title_color = DesignTokens.COLOR_WARNING_DEFAULT
	KComponentStyleHelper.resolve_optional_label(_title_label, parsed.title_key if not parsed.title_key.is_empty() else default_title_key)
	_title_label.add_theme_color_override("font_color", title_color)

	KComponentStyleHelper.resolve_optional_label(_summary_label, parsed.summary_key)
	UIIntermediary.resolve(_rewards_summary_label, "ui.result.reward_summary", {
		"gold": parsed.reward_gold,
		"exp": parsed.reward_experience,
		"seconds": parsed.elapsed_seconds
	})

	var has_penalties := not parsed.penalty_entries.is_empty()
	_penalties_label.visible = has_penalties
	if has_penalties:
		var penalty_texts: Array[String] = []
		for penalty_entry in parsed.penalty_entries:
			penalty_texts.append(str(penalty_entry))
		_penalties_label.text = ", ".join(penalty_texts)

	for child_node in _rewards_grid.get_children():
		_rewards_grid.remove_child(child_node)
		child_node.queue_free()
	for reward_entry in parsed.reward_items:
		if not (reward_entry is Dictionary):
			continue
		_append_reward_slot(reward_entry as Dictionary)

func _append_reward_slot(entry_map: Dictionary) -> void:
	var slot_control := KItemSlotClass.new()
	slot_control.item_id = str(entry_map.get("item_id", entry_map.get("id", "")))
	slot_control.item_name = str(entry_map.get("name", slot_control.item_id))
	slot_control.item_name_key = str(entry_map.get("name_key", ""))
	slot_control.rarity_level = int(entry_map.get("rarity", 1))
	slot_control.count = int(entry_map.get("quantity", entry_map.get("count", 1)))
	_rewards_grid.add_child(slot_control)

func _on_continue_pressed() -> void:
	AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.IN_GAME)
	NavManager.get_instance().pop_to_root("main_hud", navigation_params)

func _on_return_gateway_pressed() -> void:
	var esc_service := ServiceLocator.get_instance().esc_menu()
	if esc_service != null:
		esc_service.exit_to_gateway_async(func(_exit_reply: Dictionary) -> void:
			AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.WORLD_GATEWAY)
			NavManager.get_instance().pop_to_root("world_gateway")
		)
	else:
		AppLifecycleFSM.get_instance().transition_to(AppLifecycleFSM.AppState.WORLD_GATEWAY)
		NavManager.get_instance().pop_to_root("world_gateway")
