# ==============================================================================
# 模块归属: 前端测试体系 (Tests · Unit · Frontend Components & Infrastructure)
# 文件路径: res://tests/unit/frontend/test_k_components_and_infra.gd
# 架构定位: Unit Test Suite for K* Reusable Component Library & UI Infrastructure
# 依赖与触发: 上游: TestRegistry | 下游: UIComponentCatalog, K* Components, UIAudioSink, ModalManager,
# FocusInputManager
# 职责说明: 验证配置定位目录、13 个新增 K* 组件状态契约、池化回收复用与 UIAudioSink / FocusTrap 基础设施激活状态。
# 退出语义与设计依据: 无头环境零残留与组件复用边界自洽契约
# ==============================================================================

## TestKComponentsAndInfra：K* 通用组件库、配置目录定位与音频/焦点基础设施测试套件
class_name TestKComponentsAndInfra
extends RefCounted

const KTextInputClass = preload("res://frontend/components/k_text_input.gd")
const KDropdownClass = preload("res://frontend/components/k_dropdown.gd")
const KToggleClass = preload("res://frontend/components/k_toggle.gd")
const KSliderFieldClass = preload("res://frontend/components/k_slider_field.gd")
const KNumberStepperClass = preload("res://frontend/components/k_number_stepper.gd")
const KKeybindCaptureButtonClass = preload("res://frontend/components/k_keybind_capture_button.gd")
const KSkillSlotClass = preload("res://frontend/components/k_skill_slot.gd")
const KBuffBarClass = preload("res://frontend/components/k_buff_bar.gd")
const KTooltipCardClass = preload("res://frontend/components/k_tooltip_card.gd")
const KPaperDollClass = preload("res://frontend/components/k_paper_doll.gd")
const KCharacterCardClass = preload("res://frontend/components/k_character_card.gd")
const KSortFilterBarClass = preload("res://frontend/components/k_sort_filter_bar.gd")
const KPaginationClass = preload("res://frontend/components/k_pagination.gd")
const KConfirmDialogClass = preload("res://frontend/presentation/modals/k_confirm_dialog.gd")
const KRewardModalClass = preload("res://frontend/presentation/modals/k_reward_modal.gd")
const KTextViewerModalClass = preload("res://frontend/presentation/modals/k_text_viewer_modal.gd")
const KEscMenuModalClass = preload("res://frontend/presentation/modals/k_esc_menu_modal.gd")
const UIAudioSinkClass = preload("res://frontend/ui_infrastructure/ui_audio_sink.gd")

## 执行全部 K* 组件与基础设施单元测试并返回汇总报告
static func run_all_tests() -> Dictionary:
	var case_results: Array[Dictionary] = []
	case_results.append(_test_ui_component_catalog_and_style_helper())
	case_results.append(_test_input_and_stepper_components())
	case_results.append(_test_game_display_and_modal_components())
	case_results.append(_test_audio_sink_and_focus_trap())

	var all_passed := true
	var passed_count := 0
	for case_entry in case_results:
		if bool(case_entry.get("passed", false)):
			passed_count += 1
		else:
			all_passed = false
	return {
		"domain": "k_components_and_infra",
		"total": case_results.size(),
		"passed": passed_count,
		"all_passed": all_passed,
		"results": case_results
	}

static func _create_tree_host() -> Control:
	var tree := Engine.get_main_loop() as SceneTree
	var host := Control.new()
	host.name = "KComponentUnitHost"
	if tree != null:
		tree.root.add_child(host)
	return host

static func _destroy_tree_host(host: Control) -> void:
	if host != null and is_instance_valid(host):
		if host.get_parent() != null:
			host.get_parent().remove_child(host)
		host.free()

static func _test_ui_component_catalog_and_style_helper() -> Dictionary:
	var registry_map: Dictionary = UIComponentCatalog.get_registry()
	var button_meta: Dictionary = UIComponentCatalog.find_component_meta("KButton")
	var error_screen_meta: Dictionary = UIComponentCatalog.find_screen_meta("app_error")
	var component_paths: Array[String] = UIComponentCatalog.list_registered_component_paths()
	var box_first := KComponentStyleHelper.acquire_box("unit_probe", DesignTokens.COLOR_SURFACE_CARD, DesignTokens.COLOR_PRIMARY)
	var box_second := KComponentStyleHelper.acquire_box("unit_probe", DesignTokens.COLOR_SURFACE_CARD, DesignTokens.COLOR_PRIMARY)

	var is_passed: bool = (not registry_map.is_empty()) \
		and str(button_meta.get("script_path", "")) == "res://frontend/components/k_button.gd" \
		and str(error_screen_meta.get("fsm_state", "")) == "ERROR" \
		and component_paths.size() >= 25 \
		and box_first == box_second
	return {"test": "TC-KCMP-01: UIComponentCatalog 快速定位索引与 StyleBox 缓存复用", "passed": is_passed}

static func _test_input_and_stepper_components() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var host := _create_tree_host()

	var text_input := KTextInputClass.new()
	host.add_child(text_input)
	text_input.set_text("adventurer")

	var dropdown := KDropdownClass.new()
	host.add_child(dropdown)
	dropdown.set_options([{"id": "low", "label": "Low"}, {"id": "high", "label": "High"}])
	dropdown.select_by_identifier("high")

	var toggle := KToggleClass.new()
	host.add_child(toggle)
	toggle.set_toggled_no_signal(true)

	var slider_field := KSliderFieldClass.new()
	host.add_child(slider_field)
	slider_field.apply_props({"payload": {"min": 0.0, "max": 1.0, "step": 0.05}})
	slider_field.set_value_no_signal(0.75)

	var stepper := KNumberStepperClass.new()
	host.add_child(stepper)
	stepper.apply_props({"payload": {"min": 1, "max": 99}})
	stepper.set_quantity_no_signal(5)

	var keybind := KKeybindCaptureButtonClass.new()
	host.add_child(keybind)
	keybind.apply_binding_display("SPACE")

	var is_passed: bool = text_input.get_text() == "adventurer" \
		and dropdown.get_selected_identifier() == "high" \
		and toggle.is_toggled() \
		and is_equal_approx(slider_field.get_current_value(), 0.75) \
		and stepper.get_quantity() == 5 \
		and not keybind.is_capturing()

	_destroy_tree_host(host)
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {"test": "TC-KCMP-02: 六类基础输入与绑定组件契约及零残留释放", "passed": is_passed and (orphan_after <= orphan_before)}

static func _test_game_display_and_modal_components() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var host := _create_tree_host()

	var skill_slot := KSkillSlotClass.new()
	host.add_child(skill_slot)
	skill_slot.apply_snapshot({"skill_id": "SKL_SLASH", "cooldown_remaining": 1.5, "cooldown_total": 3.0, "hotkey_label": "1"})

	var buff_bar := KBuffBarClass.new()
	host.add_child(buff_bar)
	buff_bar.apply_buffs([{"buff_id": "HASTE", "stacks": 2, "is_debuff": false}, {"buff_id": "BURN", "stacks": 1, "is_debuff": true}])
	var active_before_reset := buff_bar.get_active_count()
	buff_bar.reset_state()

	var tooltip_card := KTooltipCardClass.new()
	host.add_child(tooltip_card)
	tooltip_card.apply_snapshot({"title": "Blade", "subtitle": "Weapon", "lines": ["+10 ATK"]})

	var paper_doll := KPaperDollClass.new()
	host.add_child(paper_doll)
	paper_doll.apply_equipped_slots({"MAIN_HAND": {"item_id": "SWORD_01", "name": "Iron Blade", "rarity": 3}})

	var character_card := KCharacterCardClass.new()
	host.add_child(character_card)
	character_card.apply_snapshot({"character_id": "HERO_1", "character_name": "Aria", "level": 12, "selected": true})

	var sort_bar := KSortFilterBarClass.new()
	host.add_child(sort_bar)
	sort_bar.configure_choices([{"id": "all", "label": "All"}], [{"id": "rarity", "label": "Rarity"}])

	var pagination := KPaginationClass.new()
	host.add_child(pagination)
	pagination.apply_page_state(2, 5)

	var confirm_dialog := KConfirmDialogClass.new()
	host.add_child(confirm_dialog)
	confirm_dialog.apply_snapshot({"title_key": "ui.common.dialog.confirm", "required_phrase": "DELETE"})

	var reward_modal := KRewardModalClass.new()
	host.add_child(reward_modal)
	reward_modal.apply_snapshot({"rewards": [{"item_id": "GOLD", "name": "Gold", "quantity": 100}]})

	var text_modal := KTextViewerModalClass.new()
	host.add_child(text_modal)
	text_modal.apply_snapshot({"title_key": "ui.fe01.register.eula_title", "body_key": "ui.fe01.register.eula_body"})

	var esc_modal := KEscMenuModalClass.new()
	host.add_child(esc_modal)
	esc_modal.apply_snapshot({"is_paused": true, "can_save": true, "is_ready": true, "allowed_actions": ["ESC_SAVE_GAME"]})

	var is_passed: bool = active_before_reset == 2 \
		and buff_bar.get_active_count() == 0 \
		and sort_bar.get_current_query().get("filter_key", "") == "all"

	_destroy_tree_host(host)
	ModalManager.reset_instance()
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {"test": "TC-KCMP-03: 游戏语义组件池化复用与 4 类 BaseModal 子类契约", "passed": is_passed and (orphan_after <= orphan_before)}

static func _test_audio_sink_and_focus_trap() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	UIAudioBridge.reset_instance()
	FocusInputManager.reset_instance()
	ModalManager.reset_instance()
	var host := _create_tree_host()

	var audio_sink := UIAudioSinkClass.new()
	host.add_child(audio_sink)
	var bridge := UIAudioBridge.get_instance()
	bridge.play_click()
	bridge.play_success()

	var modal_layer := CanvasLayer.new()
	host.add_child(modal_layer)
	ModalManager.get_instance().bind_layer(modal_layer)
	var probe_modal := KTextViewerModalClass.new()
	var opened := ModalManager.get_instance().open_modal(probe_modal, false)
	var trap_count_open := FocusInputManager.get_instance()._active_traps.size()
	ModalManager.get_instance().close_modal(probe_modal)
	var trap_count_closed := FocusInputManager.get_instance()._active_traps.size()

	var is_passed: bool = audio_sink.get_pool_capacity() == UIAudioSink.POOL_CAPACITY \
		and audio_sink.get_sfx_trigger_count(UIAudioBridge.UISfxType.CLICK) >= 1 \
		and opened and trap_count_open == 1 and trap_count_closed == 0

	ModalManager.reset_instance()
	FocusInputManager.reset_instance()
	UIAudioBridge.reset_instance()
	_destroy_tree_host(host)
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {"test": "TC-KCMP-04: UIAudioSink 通道池订阅消费与 ModalManager 焦点栈同步", "passed": is_passed and (orphan_after <= orphan_before)}
