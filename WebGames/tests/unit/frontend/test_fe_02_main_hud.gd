# ==============================================================================
# 模块归属: 测试体系 (Tests · Frontend Unit & View Tests)
# 文件路径: res://tests/unit/frontend/test_fe_02_main_hud.gd
# 架构定位: Frontend System & View Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_fe_runner | 上游: frontend/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 前端第2卷: 主界面 HUD 白模测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_fe_02_main_hud 测试契约
# ==============================================================================

## TestFE02MainHUD：卡拉尔世界引擎 (Kalar World Engine) - 前端第2卷: 主界面 HUD 白模测试
class_name TestFE02MainHUD
extends RefCounted

const FeMountHelper = preload("res://tests/unit/frontend/fe_mount_test_helper.gd")

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "FE Vol 02: 主界面 HUD（顶栏状态/小地图/操作栏/聊天/战报）"

	results.append(_test_top_status_bar_snapshot())
	results.append(_test_action_bar_trigger_and_cd())
	results.append(_test_chat_channel_and_terminal_buffer())
	results.append(_test_chat_input_completion())
	results.append(_test_mounted_real_main_hud())

	var passed_count: int = 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

static func _test_top_status_bar_snapshot() -> Dictionary:
	var hud = MainHUDView.new()
	hud.update_status_snapshot(85.0, 100.0, 30.0, 50.0, 8.5, 10.0, 250, 15)

	var passed: Variant = is_equal_approx(hud.stat_hp_current, 85.0) and \
				 is_equal_approx(hud.stat_mp_current, 30.0) and \
				 (hud.wallet_gold == 250) and (hud.wallet_mana_crystals == 15)
	hud.free()
	return {
		"test": "TC-FE02-01: 顶栏生理指标与货币快照数值装载与计算",
		"passed": passed
	}

static func _test_action_bar_trigger_and_cd() -> Dictionary:
	var hud = MainHUDView.new()
	var case_ready = hud.trigger_action_slot(1)
	var case_cd = hud.trigger_action_slot(2)
	var case_empty = hud.trigger_action_slot(5)

	var passed: Variant = case_ready.success and (not case_cd.success) and (case_cd.reason == "COOLDOWN_ACTIVE") and \
				 (not case_empty.success) and (case_empty.reason == "EMPTY_SLOT")
	hud.free()
	return {
		"test": "TC-FE02-02: 快捷操作栏冷却限制与槽位按键触发拦截",
		"passed": passed
	}

static func _test_chat_channel_and_terminal_buffer() -> Dictionary:
	var hud = MainHUDView.new()
	hud.switch_chat_channel(MainHUDView.ChatChannel.COMBAT)
	hud.append_terminal_log("COMBAT", "造成 128 点暴击伤害")
	hud.append_terminal_log("SYSTEM", "获得 50 经验值")

	var passed: Variant = (hud.current_channel == MainHUDView.ChatChannel.COMBAT) and \
				 (hud.message_terminal_buffer.size() == 2)
	hud.free()
	return {
		"test": "TC-FE02-03: 聊天频道切换与战报终端消息流滚动缓冲",
		"passed": passed
	}

static func _test_chat_input_completion() -> Dictionary:
	var hud := MainHUDView.new()
	# 滚动区与输入框严格区分：滚动区保留历史消息，补全只作用于输入框
	hud.append_terminal_log("SYSTEM", "历史消息")
	hud.set_chat_input("/give mithril_longsword")

	# 第一次 Tab：单击（面板未打开，无副作用）
	var first_outcome = hud.feed_chat_key_press("Key_Tab", 1000)
	# 窗口期内第二次 Tab：双击 -> 打开补全面板（最近 20 条，无最近回退默认目录）
	var second_outcome = hud.feed_chat_key_press("Key_Tab", 1150)
	var panel_passed = first_outcome.is_single_tap and second_outcome.is_double_tap and hud.completion_visible \
		and hud.completion_total_pages >= 1 and hud.completion_entries.size() >= 1

	# 补全面板不污染滚动区消息流
	var scroll_passed = hud.message_terminal_buffer.size() == 1 and hud.chat_input_text == "/give mithril_longsword"

	# 面板可见时再次 Tab：最近适配补全写入输入框命令词
	var third_outcome = hud.feed_chat_key_press("Key_Tab", 2000)
	var apply_passed = third_outcome.success and hud.chat_input_text == "/give"

	# 输入框失焦：收起补全面板并重置连按状态
	hud.blur_chat_input()
	var blur_passed: Variant = (not hud.completion_visible) and (not hud.chat_input_focused)

	var passed: Variant = panel_passed and scroll_passed and apply_passed and blur_passed
	hud.free()
	return {
		"test": "TC-FE02-04: 聊天输入框与滚动区隔离 + Tab 双击补全/单击最近适配",
		"passed": passed
	}

static func _test_mounted_real_main_hud() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var mount_handle := FeMountHelper.mount_scene("res://frontend/views/main_hud/main_hud_view.tscn", "real")
	var passed := bool(mount_handle.get("ok", false))
	var mounted_hud: MainHUDView = mount_handle.get("view", null) as MainHUDView
	if mounted_hud != null:
		mounted_hud.update_status_snapshot(90.0, 100.0, 40.0, 50.0, 9.0, 10.0, 320, 18)
		var slot_reply := mounted_hud.trigger_action_slot(1)
		mounted_hud._on_chat_input_submitted("/help")
		passed = passed and mounted_hud.is_mounted_in_tree() and mounted_hud.get_child_count() > 0 and bool(slot_reply.get("success", false)) and mounted_hud.wallet_gold == 320
	FeMountHelper.unmount_scene(mount_handle)
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FE02-05: 真场景挂载 main_hud_view.tscn（real 模式权威快照/技能槽/指令与零残留）",
		"passed": passed and (orphan_after <= orphan_before)
	}
