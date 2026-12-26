# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_event_description.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 事件发生描述系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_event_description 测试契约
# ==============================================================================

## TestEventDescriptionDomain：卡拉尔世界引擎 (Kalar World Engine) - 事件发生描述系统单元测试
class_name TestEventDescriptionDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	var domain_name: String = "事件发生描述系统（事件侧三位一体）"

	results.append(_test_normal_generation())
	results.append(_test_outcome_branch())
	results.append(_test_no_judgment())
	results.append(_test_config_as_source())
	results.append(_test_key_registration())
	results.append(_test_missing_and_unknown())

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

## TC-EVTDESC-01: 正常描述生成（全参 → 文本 {param} 填充零残留）
static func _test_normal_generation() -> Dictionary:
	var call_outcome := EventDescriptionResolver.resolve(
		"EVT_MARKET_CRASH", {"town": "中洲圣城"}, {"outcome": "base", "loss_gold": 800})
	var text: String = str(call_outcome.get("text", ""))
	var passed = call_outcome.get("success", false) \
		and text.contains("中洲圣城") \
		and text.contains("800") \
		and not text.contains("{")
	return {
		"test": "TC-EVTDESC-01: 正常描述生成（事件/上下文/结果 → {param} 填充零残留）",
		"passed": passed
	}

## TC-EVTDESC-02: 结果分支选择（outcome success/failure → 对应分支模板，base 回退）
static func _test_outcome_branch() -> Dictionary:
	var outcome_text := EventDescriptionResolver.resolve(
		"EVT_BEAST_TIDE", {"town": "瓦兰城"}, {"outcome": "success", "reward_gold": 500, "loss_soldiers": 3})
	var outcome_file := EventDescriptionResolver.resolve(
		"EVT_BEAST_TIDE", {"town": "瓦兰城"}, {"outcome": "failure", "loss_soldiers": 20})
	var passed = outcome_text.get("success", false) and str(outcome_text.get("text", "")).contains("击退了兽潮") \
		and outcome_file.get("success", false) and str(outcome_file.get("text", "")).contains("冲破城门")
	return {
		"test": "TC-EVTDESC-02: 结果分支选择（success/failure 分支模板 + base 回退）",
		"passed": passed
	}

## TC-EVTDESC-03: 不承担事件判定（生成于结果之后，输出零判定/零动作字段）
static func _test_no_judgment() -> Dictionary:
	var call_outcome := EventDescriptionResolver.resolve(
		"EVT_MARKET_CRASH", {"town": "中洲圣城"}, {"outcome": "base", "loss_gold": 100})
	var no_judgment_fields := true
	for key in call_outcome.keys():
		if key in ["action", "dispatch", "trigger", "probability", "execute"]:
			no_judgment_fields = false
	var passed = call_outcome.get("success", false) and no_judgment_fields
	return {
		"test": "TC-EVTDESC-03: 不承担事件判定（描述输出零判定/零执行字段）",
		"passed": passed
	}

## TC-EVTDESC-04: 配置为源（描述模板 100% 来自 copywriting.narrative 表）
static func _test_config_as_source() -> Dictionary:
	var descriptions: Dictionary = GameConfig.get_table("copywriting.narrative", {})
	var passed = descriptions.size() >= 2 \
		and descriptions.has("EVT_BEAST_TIDE") \
		and str(descriptions.get("EVT_BEAST_TIDE", {}).get("base", "")).contains("兽潮")
	return {
		"test": "TC-EVTDESC-04: 配置为源零内联（描述模板 100% 来自 copywriting.narrative 表）",
		"passed": passed
	}

## TC-EVTDESC-05: 描述键登记（narrative.<事件ID>.desc 名称注册表登记可查）
static func _test_key_registration() -> Dictionary:
	var shared := LocalizationRegistryCatalog.get_shared()
	var call_outcome := EventDescriptionResolver.resolve(
		"EVT_MARKET_CRASH", {"town": "中洲圣城"}, {"outcome": "base", "loss_gold": 50})
	var owner: String = shared.get_name_key_owner("narrative.EVT_MARKET_CRASH.desc")
	var passed = call_outcome.get("success", false) and owner == "narrative"
	return {
		"test": "TC-EVTDESC-05: 描述键登记（narrative.<事件ID>.desc 注册表登记，owner=narrative）",
		"passed": passed
	}

## TC-EVTDESC-06: 未配置事件与未知分支优雅拦截（不抛 Fatal）
static func _test_missing_and_unknown() -> Dictionary:
	var missing := EventDescriptionResolver.resolve("EVT_UNKNOWN", {}, {})
	var unknown_outcome := EventDescriptionResolver.resolve(
		"EVT_MARKET_CRASH", {"town": "中洲圣城"}, {"outcome": "legendary", "loss_gold": 10})
	var passed = not missing.get("success", true) and str(missing.get("code", "")) == "EVENT_DESC_MISSING" \
		and unknown_outcome.get("success", false)  # 未知 outcome 回退至 base
	return {
		"test": "TC-EVTDESC-06: 未配置事件拦截（EVENT_DESC_MISSING）+ 未知分支回退至 base",
		"passed": passed
	}
