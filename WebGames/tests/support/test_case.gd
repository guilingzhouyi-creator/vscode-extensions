# ==============================================================================
# 模块归属: 测试体系 (Tests · Test Infrastructure & Runners)
# 文件路径: res://tests/support/test_case.gd
# 架构定位: Test Base Class & Execution Support Utility
# 依赖与触发: 触发方: test_runner, tests/**/*.gd | 下游: tests/reports/
# 职责说明: 为全域测试套件提供标准化生命周期管理、强类型断言器与自动化测试结果打包
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 卡拉尔世界引擎 (Kalar World Engine) - 统一测试基类 (TestCase)
# ==============================================================================
## TestCase：为全域测试套件提供标准化生命周期管理、强类型断言器与自动化测试结果打包
class_name TestCase
extends RefCounted

## -----------------------------------------------------------------------------
## 生命周期钩子（派生类按需重写）
## -----------------------------------------------------------------------------
static func setup() -> void:
	pass

## 测试套件后置清理钩子
static func teardown() -> void:
	pass

## -----------------------------------------------------------------------------
## 核心强类型断言助手
## -----------------------------------------------------------------------------
static func assert_eq(actual, expected, _message_text: String = "") -> bool:
	return actual == expected

## 断言两值不等
static func assert_ne(actual, expected, _message_text: String = "") -> bool:
	return actual != expected

## 断言布尔条件为真
static func assert_true(condition: bool, _message_text: String = "") -> bool:
	return condition == true

## 断言布尔条件为假
static func assert_false(condition: bool, _message_text: String = "") -> bool:
	return condition == false

## 断言目标值为 null
static func assert_null(parsed_value, _message_text: String = "") -> bool:
	return parsed_value == null

## 断言目标值非 null
static func assert_not_null(parsed_value, _message_text: String = "") -> bool:
	return parsed_value != null

## 断言 actual 大于 threshold
static func assert_gt(parsed_value, threshold, _message_text: String = "") -> bool:
	return parsed_value > threshold

## 断言 actual 大于等于 threshold
static func assert_gte(parsed_value, threshold, _message_text: String = "") -> bool:
	return parsed_value >= threshold

## 断言 actual 小于 threshold
static func assert_lt(parsed_value, threshold, _message_text: String = "") -> bool:
	return parsed_value < threshold

## 断言 actual 小于等于 threshold
static func assert_lte(parsed_value, threshold, _message_text: String = "") -> bool:
	return parsed_value <= threshold

## 断言浮点数在容差范围内相等
static func assert_almost_eq(first_operand: float, second_operand: float, epsilon: float = 0.0001, _message_text: String = "") -> bool:
	return abs(first_operand - second_operand) <= epsilon

## 断言字典包含指定键
static func assert_has_key(entry_map: Dictionary, key, _message_text: String = "") -> bool:
	return entry_map.has(key)

## -----------------------------------------------------------------------------
## 标准用例包装器（消除 105 处重复的 Dictionary 组装样板）
## -----------------------------------------------------------------------------
static func make_result(test_name: String, passed: bool, extra: Dictionary = {}) -> Dictionary:
	var entry_map := { "test": test_name, "passed": passed }
	for entry_key in extra:
		entry_map[entry_key] = extra[entry_key]
	return entry_map

## 汇总测试断言数组并计算全套件通过状态
static func pack_results(domain_name: String, results: Array[Dictionary]) -> Dictionary:
	var all_passed := true
	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1
		else:
			all_passed = false

	return {
		"domain": domain_name,
		"total": results.size(),
		"total_count": results.size(),
		"passed": passed_count,
		"passed_count": passed_count,
		"all_passed": all_passed,
		"results": results
	}

## -----------------------------------------------------------------------------
## 官方 MOD 测试夹具挂载与对称卸载助手
## -----------------------------------------------------------------------------
static func mount_official_kalar_for_test(item_catalog: Variant = null) -> Dictionary:
	var official_pkg: Dictionary = ModPackageDiscoverySolver.load_full_mod_package_from_dir("res://mods/official_kalar")
	if official_pkg.is_empty():
		return {"success": false, "error_code": "ERR_OFFICIAL_MOD_MISSING"}
	var adapt_outcome: Dictionary = ModPrecheckAndAdaptationSolver.precheck_and_adapt_mod_list([official_pkg], ["official_kalar"])
	var override_summary: Dictionary = Tier3ContentOverrideLoader.apply_enabled_packages([official_pkg], item_catalog)
	WorldSessionRuntimeService.set_active_mod_context(["official_kalar"], adapt_outcome.get("adapted_manifest", {}))
	return {
		"success": bool(adapt_outcome.get("success", false)) and bool(override_summary.get("success", false)),
		"package": official_pkg,
		"adaptation": adapt_outcome,
		"override_summary": override_summary
	}

## 卸载测试期间挂载的 MOD 覆盖层恢复基础配置
static func unmount_mod_overlay_for_test(item_catalog: Variant = null) -> void:
	Tier3ContentOverrideLoader.revert_all_overrides(item_catalog)
	GameConfig.clear_mod_overlay_tables()
	WorldSessionRuntimeService.set_active_mod_context([], {})
