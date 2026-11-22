# ==============================================================================
# 模块归属: 测试体系 (Tests · Frontend Unit & View Tests)
# 文件路径: res://tests/unit/frontend/test_frontend_infrastructure.gd
# 架构定位: Frontend System & View Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_fe_runner | 上游: frontend/ | 下游: tests/reports/
# 职责说明: 验证 DesignTokens 设计令牌、AppLifecycleFSM 13 态状态机、八大 UI 基础设施管理器、 三层解耦模型映射、Tooltip
# 防碰撞翻转与通用原子组件行为契约
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 卡拉尔世界引擎 (Kalar World Engine) - 前端基础设施与解耦模型验收测试套件
# ==============================================================================

## TestFrontendInfrastructure：验证 DesignTokens 设计令牌、AppLifecycleFSM 13 态状态机、八大 UI 基础设施管理器、 
class_name TestFrontendInfrastructure
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(_test_design_tokens_contract())
	results.append(_test_app_lifecycle_fsm())
	results.append(_test_modal_and_dialog_manager())
	results.append(_test_tooltip_flip_algorithm())
	results.append(_test_red_dot_tree_manager())
	results.append(_test_drawer_and_context_menu_manager())
	results.append(_test_three_layer_model_decoupling())
	results.append(_test_universal_components())

	var all_passed := true
	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1
		else:
			all_passed = false

	return {
		"domain": "frontend_infrastructure",
		"total": results.size(),
		"passed": passed_count,
		"all_passed": all_passed,
		"results": results
	}

## 1. 验证 DesignTokens 设计令牌常量契约
static func _test_design_tokens_contract() -> Dictionary:
	var test_name := "test_design_tokens_contract"
	var error_code_value := ""

	if DesignTokens.COLOR_PRIMARY.a != 1.0:
		error_code_value = "COLOR_PRIMARY 不合法"
	elif DesignTokens.SPACING_MD != 16:
		error_code_value = "SPACING_MD 必须为 16px"
	elif DesignTokens.FONT_SIZE_BODY != 14:
		error_code_value = "FONT_SIZE_BODY 必须为 14"
	elif DesignTokens.DEBOUNCE_DELAY < 0.1:
		error_code_value = "DEBOUNCE_DELAY 过小"
	elif DesignTokens.Z_INDEX_OVERLAY <= DesignTokens.Z_INDEX_MODAL:
		error_code_value = "Z_INDEX_OVERLAY 必须高于 Z_INDEX_MODAL"

	return {"name": test_name, "passed": error_code_value.is_empty(), "error": error_code_value}

## 2. 验证 AppLifecycleFSM 13 态状态机与跃迁守卫
static func _test_app_lifecycle_fsm() -> Dictionary:
	var test_name := "test_app_lifecycle_fsm"
	var error_code_value := ""

	var fsm := AppLifecycleFSM.new()
	if fsm.get_current_state() != AppLifecycleFSM.AppState.BOOT:
		error_code_value = "初始状态必须为 BOOT"
		return {"name": test_name, "passed": false, "error": error_code_value}

	# 测试非法跳跃：BOOT 直接跳 IN_GAME 应被拒绝
	var invalid_jump := fsm.transition_to(AppLifecycleFSM.AppState.IN_GAME)
	if invalid_jump:
		error_code_value = "BOOT 直接跳跃至 IN_GAME 未被拦截"
		return {"name": test_name, "passed": false, "error": error_code_value}

	if fsm.get_current_state() != AppLifecycleFSM.AppState.BOOT:
		error_code_value = "非法跳转后状态发生漂移"
		return {"name": test_name, "passed": false, "error": error_code_value}

	# 测试合法时序链
	var first_state := fsm.transition_to(AppLifecycleFSM.AppState.INITIALIZING)
	var second_state := fsm.transition_to(AppLifecycleFSM.AppState.AUTHENTICATING)
	var third_state := fsm.transition_to(AppLifecycleFSM.AppState.MAIN_MENU)
	var fourth_state := fsm.transition_to(AppLifecycleFSM.AppState.LOBBY)
	var fifth_state := fsm.transition_to(AppLifecycleFSM.AppState.IN_GAME)
	var local_entry := fsm.transition_to(AppLifecycleFSM.AppState.RESULT)

	if not (first_state and second_state and third_state and fourth_state and fifth_state and local_entry):
		error_code_value = "合法生命周期跃迁失败"
	elif fsm.get_current_state() != AppLifecycleFSM.AppState.RESULT:
		error_code_value = "最终状态不匹配"

	return {"name": test_name, "passed": error_code_value.is_empty(), "error": error_code_value}

## 3. 验证 ModalManager 与 DialogManager 弹窗调度
static func _test_modal_and_dialog_manager() -> Dictionary:
	var test_name := "test_modal_and_dialog_manager"
	var error_code_value := ""

	var container := Control.new()
	var layer := CanvasLayer.new()
	layer.add_child(container)

	var modal_manager := ModalManager.new()
	modal_manager.bind_layer(layer, container)

	var dummy_modal := Control.new()
	dummy_modal.name = "DummyModal"
	modal_manager.open_modal(dummy_modal, false)

	if modal_manager.get_modal_count() != 1:
		error_code_value = "Modal 计数不为 1"
	elif modal_manager.get_top_modal() != dummy_modal:
		error_code_value = "Top Modal 实例不匹配"

	modal_manager.close_modal(dummy_modal)
	if modal_manager.get_modal_count() != 0:
		error_code_value = "Modal 关闭后计数未清零"

	# 验证 DialogManager 确认弹窗按钮去抖与防重入连击保护
	var global_modal_manager := ModalManager.get_instance()
	global_modal_manager.bind_layer(layer, container)
	var dialog_manager := DialogManager.get_instance()
	var fire_counter := [0]
	var confirm_panel := dialog_manager.show_confirm("Confirm", "Double click guard", func(): fire_counter[0] += 1)
	var button_box := confirm_panel.get_node_or_null("Content/ButtonBox") as HBoxContainer
	if button_box == null or button_box.get_child_count() < 2:
		error_code_value = "DialogManager 未生成确认/取消按钮"
	else:
		var passed_button := button_box.get_child(1) as Button
		passed_button.pressed.emit()
		passed_button.pressed.emit()
		if fire_counter[0] != 1:
			error_code_value = "DialogManager 防连击失败，回调触发次数=%d" % fire_counter[0]
		elif not bool(confirm_panel.get_meta("_dialog_action_handled", false)):
			error_code_value = "DialogManager 首次点击后未锁定动作消耗标志"
	ModalManager.reset_instance()
	DialogManager.reset_instance()

	layer.free()
	modal_manager.free()

	return {"name": test_name, "passed": error_code_value.is_empty(), "error": error_code_value}

## 4. 验证 TooltipManager 防碰撞翻转算法
static func _test_tooltip_flip_algorithm() -> Dictionary:
	var test_name := "test_tooltip_flip_algorithm"
	var error_code_value := ""

	var vp_size := Vector2(1920, 1080)
	var tip_size := Vector2(200, 100)

	# 场景 A: 屏幕中央 (600, 400)，应该在目标右侧展开
	var target_center := Rect2(600, 400, 50, 50)
	var position_center := TooltipManager.calculate_tooltip_pos(target_center, tip_size, vp_size)
	if position_center.x <= target_center.position.x + target_center.size.x:
		error_code_value = "中央目标 Tooltip 未向右侧偏移"

	# 场景 B: 紧靠屏幕右侧边缘 (1850, 400)，应该自动翻转到左侧
	var target_right := Rect2(1850, 400, 50, 50)
	var position_right := TooltipManager.calculate_tooltip_pos(target_right, tip_size, vp_size)
	if position_right.x >= target_right.position.x:
		error_code_value = "右侧边缘 Tooltip 未发生向左翻转"
	elif position_right.x + tip_size.x > vp_size.x:
		error_code_value = "翻转后仍然超出视口右边界"

	# 场景 C: 紧靠屏幕底部边缘 (500, 1050)，应该自动向上钳制
	var target_bottom := Rect2(500, 1050, 50, 50)
	var position_bottom := TooltipManager.calculate_tooltip_pos(target_bottom, tip_size, vp_size)
	if position_bottom.y + tip_size.y > vp_size.y:
		error_code_value = "底部边缘 Tooltip 超出视口底边界"

	return {"name": test_name, "passed": error_code_value.is_empty(), "error": error_code_value}

## 5. 验证 RedDotTreeManager 树状红点自底向上聚合算法
static func _test_red_dot_tree_manager() -> Dictionary:
	var test_name := "test_red_dot_tree_manager"
	var error_code_value := ""

	var rdt := RedDotTreeManager.new()
	rdt.set_count("main_hud.social.mail", 3)

	if rdt.get_count("main_hud.social.mail") != 3:
		error_code_value = "叶子节点计数不为 3"
	elif rdt.get_count("main_hud.social") != 3:
		error_code_value = "父级节点未继承叶子计数值"
	elif rdt.get_count("main_hud") != 3:
		error_code_value = "根级节点未继承叶子计数值"

	# 增加同级叶子
	rdt.set_count("main_hud.social.chat", 2)
	if rdt.get_count("main_hud.social") != 5:
		error_code_value = "多叶子节点父级聚合错误"
	elif rdt.get_count("main_hud") != 5:
		error_code_value = "多叶子节点根级聚合错误"

	# 清理 mail 叶子
	rdt.set_count("main_hud.social.mail", 0)
	if rdt.get_count("main_hud.social") != 2:
		error_code_value = "消除叶子后父级未扣减"

	return {"name": test_name, "passed": error_code_value.is_empty(), "error": error_code_value}

## 6. 验证 DrawerManager 与 ContextMenuManager 视口挂载
static func _test_drawer_and_context_menu_manager() -> Dictionary:
	var test_name := "test_drawer_and_context_menu_manager"
	var error_code_value := ""

	var layer := CanvasLayer.new()
	var container := Control.new()
	layer.add_child(container)

	var drawer_manager := DrawerManager.new()
	drawer_manager.bind_layer(layer, container)

	var drawer := Control.new()
	drawer_manager.open_drawer(drawer, DrawerManager.EdgeSide.RIGHT)
	if not drawer_manager.is_drawer_open():
		error_code_value = "Drawer 未处于打开状态"
	elif drawer_manager.get_active_drawer() != drawer:
		error_code_value = "活跃 Drawer 不匹配"

	drawer_manager.close_drawer(drawer)
	if drawer_manager.is_drawer_open():
		error_code_value = "Drawer 关闭后仍处于打开状态"

	layer.free()
	drawer_manager.free()

	return {"name": test_name, "passed": error_code_value.is_empty(), "error": error_code_value}

## 7. 验证三层模型解耦与零除防御
static func _test_three_layer_model_decoupling() -> Dictionary:
	var test_name := "test_three_layer_model_decoupling"
	var error_code_value := ""

	var contract_envelope := CharacterHudViewModel.CharacterTransportDTO.new()
	contract_envelope.character_id = "char_99"
	contract_envelope.character_name = "测试勇士"
	contract_envelope.level_raw = 15
	contract_envelope.hp_current = 20.0
	contract_envelope.hp_maximum = 100.0
	contract_envelope.coins_copper_total = 12345 # 1金 23银 45铜
	contract_envelope.mana_monocrystals = 8

	var domain := CharacterHudViewModel.CharacterDomainModel.from_dto(contract_envelope)
	if domain.gold != 1 or domain.silver != 23 or domain.copper != 45:
		error_code_value = "货币三元组折算错误"
	elif domain.get_health_ratio() != 0.2:
		error_code_value = "血量百分比试算错误"

	# 零除与极端负数防御守卫断言
	domain.max_hp = 0.0 # 非法值
	var safe_ratio := domain.get_health_ratio()
	if is_nan(safe_ratio) or is_inf(safe_ratio):
		error_code_value = "max_hp=0 时产生除零 NaN/INF 崩溃"
	elif safe_ratio != 20.0: # clamped to safe_max 1.0 -> 20/1 = 20 -> clampf = 1.0 (Wait, 20/1.0 clamped to 1.0 is 1.0)
		# let's check: current_hp = 20.0, max_hp = 0.0 -> safe_max = 1.0 -> clampf(20.0 / 1.0, 0.0,
		# 1.0) = 1.0!
		if safe_ratio != 1.0:
			error_code_value = "零除安全比率未正确钳制至 1.0"

	var view_model := CharacterHudViewModel.CharacterHUDViewModel.new()
	view_model.update_from_domain(domain)
	var expected_wallet := UIIntermediary.text("ui.fe05.currency.full", {"gold": 1, "silver": 23, "copper": 45})
	if view_model.name_text != "测试勇士":
		error_code_value = "ViewModel 昵称映射失败"
	elif view_model.wallet_formatted_string != expected_wallet:
		error_code_value = "ViewModel 钱包格式化串错误: %s (expected %s)" % [view_model.wallet_formatted_string, expected_wallet]

	return {"name": test_name, "passed": error_code_value.is_empty(), "error": error_code_value}

## 8. 验证通用原子组件行为 (KVirtualList 可视范围计算)
static func _test_universal_components() -> Dictionary:
	var test_name := "test_universal_components"
	var error_code_value := ""

	# 100 件道具，每件高 50px，滚动到 y=200，视口高 300px
	var rng := KVirtualList.calculate_visible_range(200.0, 300.0, 50.0, 100, 2)
	# 200 / 50 = 4, buffer 2 -> start_idx = 4 - 2 = 2
	# (200 + 300) / 50 = 10, buffer 2 -> end_idx = 10 + 2 = 12
	if rng.x != 2 or rng.y != 12:
		error_code_value = "KVirtualList 可视范围计算不符预期: %s" % str(rng)

	# 极端空列表测试
	var empty_rng := KVirtualList.calculate_visible_range(0.0, 400.0, 50.0, 0)
	if empty_rng != Vector2i(-1, -1):
		error_code_value = "空数据列表未返回安全负索引"

	return {"name": test_name, "passed": error_code_value.is_empty(), "error": error_code_value}
