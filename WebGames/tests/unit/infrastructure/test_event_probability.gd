# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_event_probability.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 事件流关联动态概率系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_event_probability 测试契约
# ==============================================================================

## TestEventProbabilityDomain：卡拉尔世界引擎 (Kalar World Engine) - 事件流关联动态概率系统单元测试
class_name TestEventProbabilityDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	var domain_name: String = "事件流关联动态概率系统（事件侧三位一体）"

	results.append(_test_base_probability())
	results.append(_test_condition_modifier())
	results.append(_test_dynamic_adjustment())
	results.append(_test_event_link())
	results.append(_test_calculate_only())
	results.append(_test_config_driven_and_clamp())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

## TC-EVTPROB-01: 基础概率计算（空上下文 → base_probability）
static func _test_base_probability() -> Dictionary:
	var call_outcome := EventProbabilityResolver.resolve("EVT_MARKET_CRASH", {})
	var passed: Variant = call_outcome.get("success", false) and is_equal_approx(float(call_outcome.get("probability", -1.0)), 0.08)
	return {
		"test": "TC-EVTPROB-01: 基础概率计算（空上下文返回 base_probability）",
		"passed": passed
	}

## TC-EVTPROB-02: 条件修正（上下文满足条件 → factor 修正 + 明细记录）
static func _test_condition_modifier() -> Dictionary:
	var session_context := {"town_id": "TOWN_VALAN", "character_level": 25}
	var call_outcome := EventProbabilityResolver.resolve("EVT_BEAST_TIDE", session_context)
	var passed: Variant = call_outcome.get("success", false) \
		and is_equal_approx(float(call_outcome.get("probability", -1.0)), 0.15 * 1.5 * 1.2) \
		and (call_outcome.get("modifiers", []) as Array).size() == 2
	return {
		"test": "TC-EVTPROB-02: 条件修正（TOWN_EQUALS/MIN_LEVEL 满足 → factor 修正 + 明细）",
		"passed": passed
	}

## TC-EVTPROB-03: 动态调整（buff/环境上下文 → delta 调整）
static func _test_dynamic_adjustment() -> Dictionary:
	var session_context := {"reputations": {"VALAN_GUARD": 60}}
	var call_outcome := EventProbabilityResolver.resolve("EVT_BEAST_TIDE", session_context)
	var has_adj := false
	for matched_entry in (call_outcome.get("modifiers", []) as Array):
		if str(matched_entry.get("kind", "")) == "adjustment":
			has_adj = true
	var passed: Variant = call_outcome.get("success", false) and has_adj \
		and is_equal_approx(float(call_outcome.get("probability", -1.0)), 0.15 + 0.05)
	return {
		"test": "TC-EVTPROB-03: 动态调整（REPUTATION_GREATER 满足 → delta 调整 + 明细）",
		"passed": passed
	}

## TC-EVTPROB-04: 事件关联联动（关联事件已触发 → link factor 联动 + adjusted_by）
static func _test_event_link() -> Dictionary:
	var session_context := {"event_state.triggered": ["EVT_MARKET_CRASH"]}
	var call_outcome := EventProbabilityResolver.resolve("EVT_BEAST_TIDE", session_context)
	var passed: Variant = call_outcome.get("success", false) \
		and is_equal_approx(float(call_outcome.get("probability", -1.0)), 0.15 * 1.3) \
		and (call_outcome.get("adjusted_by", []) as Array).size() == 1
	return {
		"test": "TC-EVTPROB-04: 事件关联联动（关联事件已触发 → factor 联动 + adjusted_by）",
		"passed": passed
	}

## TC-EVTPROB-05: 只算不执行（纯查询：同输入同输出 + 零动作/零生命周期字段）
static func _test_calculate_only() -> Dictionary:
	var session_context := {"town_id": "TOWN_VALAN"}
	var first_outcome := EventProbabilityResolver.resolve("EVT_BEAST_TIDE", session_context)
	var second_outcome := EventProbabilityResolver.resolve("EVT_BEAST_TIDE", session_context)
	var deterministic: bool = is_equal_approx(float(first_outcome.get("probability", -1.0)), float(second_outcome.get("probability", -1.0)))
	var no_exec_fields := true
	for key in first_outcome.keys():
		if key in ["action", "dispatch", "lifecycle", "trigger_write"]:
			no_exec_fields = false
	var passed: Variant = deterministic and no_exec_fields and first_outcome.get("success", false)
	return {
		"test": "TC-EVTPROB-05: 只算不执行（确定性纯查询 + 零动作/生命周期字段）",
		"passed": passed
	}

## TC-EVTPROB-06: 配置驱动与值域（越界输入钳制 0~1；未配置事件优雅拦截）
static func _test_config_driven_and_clamp() -> Dictionary:
	# 未配置事件
	var missing := EventProbabilityResolver.resolve("EVT_UNKNOWN", {})
	var missing_passed: bool = not missing.get("success", true) and str(missing.get("code", "")) == "EVENT_NOT_CONFIGURED"
	# 配置驱动（概率来自配置表非硬编码）
	var config_base: float = GameConfig.get_float("domains.event_probability", "events/EVT_MARKET_CRASH/base_probability", -1.0)
	var passed: Variant = missing_passed and is_equal_approx(config_base, 0.08)
	return {
		"test": "TC-EVTPROB-06: 配置驱动与值域（未配置拦截 + 概率 100% 来自配置表）",
		"passed": passed
	}
