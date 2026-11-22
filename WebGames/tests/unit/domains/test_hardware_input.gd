# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_hardware_input.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 32 多硬件输入系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_hardware_input 测试契约
# ==============================================================================

## TestHardwareInputDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 32 多硬件输入系统单元测试
class_name TestHardwareInputDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 32: 多硬件输入感知与自适应控制器调度系统"

	results.append(_test_device_hot_swap_and_prompt())
	results.append(_test_stick_radial_deadzone_filter())
	results.append(_test_action_rebinding())
	results.append(_test_tab_double_tap_detection())
	# 新增：死区区间倒置守卫
	results.append(_test_deadzone_inverted_config_safe())

	var passed_count := 0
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

static func _test_device_hot_swap_and_prompt() -> Dictionary:
	var state := InputDeviceStateAggregate.new()

	# 初始为键鼠
	var prompt_kbd1 = state.get_ui_button_prompt("interact") # "[E]"

	# 收到手柄摇杆事件 -> 热切换为手柄模式
	var swapped_1 = AdaptiveInputFilterSolver.handle_device_input_event(state, "JOYPAD_BUTTON", 1000)
	var prompt_joy = state.get_ui_button_prompt("interact") # "(ButtonA)"

	# 收到键盘按下事件 -> 热切换回键鼠模式
	var swapped_2 = AdaptiveInputFilterSolver.handle_device_input_event(state, "KEYBOARD", 1050)
	var prompt_kbd2 = state.get_ui_button_prompt("interact") # "[E]"

	var passed: Variant = (prompt_kbd1 == "[E]") and swapped_1 and (prompt_joy == "(ButtonA)") and swapped_2 and (prompt_kbd2 == "[E]")
	return {
		"test": "TC-INPUT-01: 键鼠与手柄毫秒级自适应热切换与 UI 提示热更新",
		"passed": passed
	}

static func _test_stick_radial_deadzone_filter() -> Dictionary:
	# 1. 处于内部死区内 (0.10 < 0.15) -> 过滤为 0
	var entry_drift: Variant = Vector2(0.08, 0.06) # length = 0.10
	var filtered_drift = AdaptiveInputFilterSolver.filter_radial_deadzone(entry_drift, 0.15, 0.95)

	# 2. 超过外部死区 (0.98 > 0.95) -> 饱和归一化为 1.0
	var entry_full: Variant = Vector2(0.98, 0.0)
	var filtered_full = AdaptiveInputFilterSolver.filter_radial_deadzone(entry_full, 0.15, 0.95)

	# 3. 中间线性重映射 (0.55 在 [0.15, 0.95] 中间 -> (0.55-0.15)/0.80 = 0.5)
	var entry_mid: Variant = Vector2(0.55, 0.0)
	var filtered_mid = AdaptiveInputFilterSolver.filter_radial_deadzone(entry_mid, 0.15, 0.95)

	var passed: Variant = (filtered_drift == Vector2.ZERO) and (is_equal_approx(filtered_full.length(), 1.0)) and (is_equal_approx(filtered_mid.length(), 0.5))
	return {
		"test": "TC-INPUT-02: 摇杆径向圆形死区非线性滤波与防硬件漂移",
		"passed": passed
	}

static func _test_action_rebinding() -> Dictionary:
	var state := InputDeviceStateAggregate.new()

	var is_passed = ActionRebindingService.rebind_action(state, "interact", "Key_F", 0)
	var path_entry = state.get_ui_button_prompt("interact")

	var passed: Variant = is_passed and (path_entry == "[F]")
	return {
		"test": "TC-INPUT-03: 玩家动作键位重映射与热应用",
		"passed": passed
	}

static func _test_tab_double_tap_detection() -> Dictionary:
	var detector := TabDoubleTapDetector.new()

	# 非 Tab 键：重置连按状态并返回非 Tab
	var case_non = detector.feed_key_press("Key_A", 1000)
	# 首次 Tab：单击
	var first_outcome = detector.feed_key_press("Key_Tab", 2000)
	# 窗口期（300ms）内再次 Tab：双击
	var second_outcome = detector.feed_key_press("Key_Tab", 2200)
	# 双击后状态重置；窗口期外按下视为新单击
	var third_outcome = detector.feed_key_press("Key_Tab", 10000)
	# 窗口期内再按：双击
	var fourth_outcome = detector.feed_key_press("Key_Tab", 10050)
	# 双击重置后单次 Tab：单击
	var fifth_outcome = detector.feed_key_press("Key_Tab", 10200)

	var passed: Variant = (not case_non.is_tab) and case_non.is_double_tap == false \
		and first_outcome.is_single_tap and (not first_outcome.is_double_tap) \
		and (not second_outcome.is_single_tap) and second_outcome.is_double_tap \
		and third_outcome.is_single_tap \
		and fourth_outcome.is_double_tap \
		and fifth_outcome.is_single_tap
	return {
		"test": "TC-INPUT-04: Tab 键双击组合检测（窗口期/单击/双击/重置）",
		"passed": passed
	}

## L1：死区区间守卫——倒置/相等配置（outer<=inner）不得除零/负 magnitude（防崩溃回归）
static func _test_deadzone_inverted_config_safe() -> Dictionary:
	# 正常区间：raw 落中段 → 线性重映射 ∈ (0,1)，无 NaN
	var normal := AdaptiveInputFilterSolver.filter_radial_deadzone(Vector2(0.5, 0.0), 0.15, 0.95)
	var normal_passed = normal.x > 0.0 and normal.x < 1.0 and normal.x == normal.x and normal.y == normal.y
	# 倒置（outer<inner）：旧实现分母 ≤0 → 除零/负 magnitude 风险；新守卫钳 EPS 后输出有界有限
	var inverted := AdaptiveInputFilterSolver.filter_radial_deadzone(Vector2(0.4, 0.0), 0.5, 0.2)
	var inverted_passed: Variant = inverted == Vector2.ZERO or (inverted.x == inverted.x and inverted.y == inverted.y)
	# 相等（outer==inner==0.5）：raw>=outer → 单位向量；raw<inner → 零向量（均不崩溃）
	var eq_hi := AdaptiveInputFilterSolver.filter_radial_deadzone(Vector2(0.6, 0.0), 0.5, 0.5)
	var eq_lo := AdaptiveInputFilterSolver.filter_radial_deadzone(Vector2(0.3, 0.0), 0.5, 0.5)
	var eq_passed: Variant = is_equal_approx(eq_hi.length(), 1.0) and eq_lo == Vector2.ZERO
	var passed: Variant = normal_passed and inverted_passed and eq_passed
	return {
		"test": "TC-INPUT-05: 死区区间倒置守卫（L1：倒置/相等配置不除零不崩溃）",
		"passed": passed
	}
