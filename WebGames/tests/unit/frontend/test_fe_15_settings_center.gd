# ==============================================================================
# 模块归属: 测试体系 (Tests · Frontend Unit & View Tests)
# 文件路径: res://tests/unit/frontend/test_fe_15_settings_center.gd
# 架构定位: Frontend System & View Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_fe_runner | 上游: frontend/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 前端第15卷: 设置中心系统白模测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_fe_15_settings_center 测试契约
# ==============================================================================

## TestFE15SettingsCenter：卡拉尔世界引擎 (Kalar World Engine) - 前端第15卷: 设置中心系统白模测试
class_name TestFE15SettingsCenter
extends RefCounted

const FeMountHelper = preload("res://tests/unit/frontend/fe_mount_test_helper.gd")

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "FE Vol 15: 设置中心系统（音画/多语言/15秒回滚）"

	results.append(_test_audio_volume_sliders())
	results.append(_test_resolution_15s_rollback_prompt())
	results.append(_test_locale_switch())
	results.append(_test_mounted_real_settings_center())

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

static func _test_audio_volume_sliders() -> Dictionary:
	var view = SettingsCenterView.new()
	view.set_volumes(0.8, 0.6, 0.9)

	var passed: Variant = is_equal_approx(view.volume_master, 0.8) and is_equal_approx(view.volume_bgm, 0.6)
	view.free()
	return {
		"test": "TC-FE15-01: 主音量与BGM/SE分路音量滑块响应",
		"passed": passed
	}

static func _test_resolution_15s_rollback_prompt() -> Dictionary:
	var view = SettingsCenterView.new()
	view.apply_resolution_with_countdown("2560x1440")
	var is_counting = view.is_in_resolution_revert_countdown and is_equal_approx(view.revert_seconds_remain, 15.0)
	view.confirm_resolution_change()
	var is_confirmed: Variant = not view.is_in_resolution_revert_countdown

	var passed: Variant = is_counting and is_confirmed and (view.selected_resolution == "2560x1440")
	view.free()
	return {
		"test": "TC-FE15-02: 分辨率切换15秒安全回滚倒计时与确认",
		"passed": passed
	}

static func _test_locale_switch() -> Dictionary:
	var view = SettingsCenterView.new()
	var test_label := Label.new()
	UIIntermediary.switch_locale("zh_CN")
	var text_zh := UIIntermediary.resolve(test_label, "ui.common.back")
	view.switch_locale("en_US")
	var text_en := test_label.text
	var passed: Variant = (view.selected_locale == "en_US") and (text_zh == "返回") and (text_en == "Back")
	UIIntermediary.switch_locale("zh_CN")
	test_label.free()
	view.free()
	return {
		"test": "TC-FE15-03: 国际化多语言即时热切状态保持与节点文本响应",
		"passed": passed
	}

static func _test_mounted_real_settings_center() -> Dictionary:
	var orphan_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var mount_handle := FeMountHelper.mount_scene("res://frontend/views/settings_center/settings_center_view.tscn", "real")
	var passed := bool(mount_handle.get("ok", false))
	var mounted_view: SettingsCenterView = mount_handle.get("view", null) as SettingsCenterView
	if mounted_view != null:
		var locale_count: int = mounted_view.option_language.item_count if mounted_view.option_language != null else 0
		mounted_view._tabs.on_master_volume_changed(0.65)
		mounted_view.switch_locale("en_US")
		mounted_view.switch_locale("zh_CN")
		passed = passed and mounted_view.is_mounted_in_tree() and mounted_view.get_child_count() > 0 and (locale_count == 2)
	FeMountHelper.unmount_scene(mount_handle)
	var orphan_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	return {
		"test": "TC-FE15-04: 真场景挂载 settings_center_view.tscn（real 模式双语集齐与零残留）",
		"passed": passed and (orphan_after <= orphan_before)
	}
