# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_game_settings.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 26 全局设置系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_game_settings 测试契约
# ==============================================================================

## TestGameSettingsDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 26 全局设置系统单元测试
class_name TestGameSettingsDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 26: 全局设置中心与渲染管线配置系统"

	results.append(_test_settings_serialization_and_persistence())
	results.append(_test_settings_validation_and_clamp())
	results.append(_test_auto_revert_safety_guard())
	# 新增：反序列化子段类型守卫
	results.append(_test_corrupt_section_type_falls_back())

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

static func _test_settings_serialization_and_persistence() -> Dictionary:
	var first_state := GameSettingsAggregate.new()
	first_state.audio_settings["master_volume"] = 0.65
	first_state.render_settings["resolution_width"] = 2560
	first_state.render_settings["resolution_height"] = 1440

	var serialized_string = SettingsPersistenceService.save_to_memory_string(first_state)

	var second_state := GameSettingsAggregate.new()
	var load_passed = SettingsPersistenceService.load_from_memory_string(second_state, serialized_string)

	var passed: Variant = load_passed and (is_equal_approx(second_state.audio_settings["master_volume"], 0.65)) and (second_state.render_settings["resolution_width"] == 2560)
	return {
		"test": "TC-SET-01: 全局设置序列化与反序列化完整性",
		"passed": passed
	}

static func _test_settings_validation_and_clamp() -> Dictionary:
	var text_sample := GameSettingsAggregate.new()
	text_sample.audio_settings["bgm_volume"] = 2.5 # 超界
	text_sample.ui_visual_settings["ui_scale"] = 0.2 # 过小

	var driver := SettingsApplyDriver.new()
	driver.validate_and_sanitize(text_sample)

	var passed: Variant = (text_sample.audio_settings["bgm_volume"] == 1.0) and (text_sample.ui_visual_settings["ui_scale"] == 0.75)
	return {
		"test": "TC-SET-02: 设置数值边界防护与自适应 Clamp 修正",
		"passed": passed
	}

static func _test_auto_revert_safety_guard() -> Dictionary:
	var text_sample := GameSettingsAggregate.new()
	text_sample.render_settings["resolution_width"] = 1920
	text_sample.render_settings["resolution_height"] = 1080

	var driver := SettingsApplyDriver.new()
	driver.apply_resolution_with_revert_guard(text_sample, 3840, 2160, "EXCLUSIVE_FULLSCREEN")

	# 模拟 16 秒后未确认
	var reverted = driver.tick_revert_timer(16.0, text_sample)
	var passed: Variant = reverted and (text_sample.render_settings["resolution_width"] == 1920) and (text_sample.render_settings["resolution_height"] == 1080)
	return {
		"test": "TC-SET-03: 分辨率切换 15 秒未确认安全自动回滚",
		"passed": passed
	}

## L5：反序列化子段类型守卫——损坏文件（audio 非 Dictionary）不再 typed 崩溃，回退默认段
static func _test_corrupt_section_type_falls_back() -> Dictionary:
	var text_sample := GameSettingsAggregate.new()
	var default_audio: float = text_sample.audio_settings.get("master_volume", 0.0)

	text_sample.deserialize({ "audio": "CORRUPTED" }) # 旧实现：var a: Dictionary = data["audio"] 运行错误
	var crash_free = is_equal_approx(float(text_sample.audio_settings.get("master_volume", 0.0)), default_audio)

	text_sample.deserialize({ "audio": { "master_volume": 0.3 }, "render": 42 })
	var merge_passed = is_equal_approx(float(text_sample.audio_settings.get("master_volume", 0.0)), 0.3) \
		and is_equal_approx(float(text_sample.render_settings.get("resolution_width", 0)), 1920.0)
	var passed: Variant = crash_free and merge_passed
	return { "test": "TC-SET-04: 子段类型守卫（L5：坏类型回退默认、合法段正常合并）", "passed": passed }
