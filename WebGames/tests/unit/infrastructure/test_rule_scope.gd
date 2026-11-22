# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_rule_scope.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 单元测试：配置驱动与规则执行体系
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_rule_scope 测试契约
# ==============================================================================

## TestRuleScopeDomain：单元测试：配置驱动与规则执行体系
class_name TestRuleScopeDomain
extends RefCounted

const GLOBAL_RULES := {
	"combinator": "AND",
	"rules": [
		{ "rule_id": "min_play_seconds", "metric_key": "accumulated_play_seconds", "operator": "gte", "value": 3600 },
		{ "rule_id": "min_level", "metric_key": "character_level_metric", "operator": "gte", "value": 5 }
	]
}

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "配置驱动与规则执行体系验收"

	results.append(_test_scope_override())
	results.append(_test_negate_rule())
	results.append(_test_runtime_metrics_no_residue())
	results.append(_test_invalid_rule_rejected())
	results.append(_test_no_rules_default_allowed())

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

## TC-RULE-S4-01: 作用域覆盖（兑换码级覆盖全局同 rule_id）
static func _test_scope_override() -> Dictionary:
	var voucher_rules := {
		"combinator": "AND",
		"rules": [
			{ "rule_id": "min_level", "metric_key": "character_level_metric", "operator": "gte", "value": 50 }
		]
	}
	var merged := CDKeyEligibilityRuleEngine.merge_rules(GLOBAL_RULES, voucher_rules)
	# 同 rule_id（min_level）被兑换码级覆盖为 50；min_play_seconds 保留全局
	var count: int = int(merged.get("rules", []).size())
	var passed: Variant = count == 2 \
		and CDKeyEligibilityRuleEngine.evaluate(
			{ "accumulated_play_seconds": 7200, "character_level_metric": 30 }, merged
		).get("allowed", false) == false \
		and CDKeyEligibilityRuleEngine.evaluate(
			{ "accumulated_play_seconds": 7200, "character_level_metric": 60 }, merged
		).get("allowed", false) == true
	return { "test": "TC-RULE-S4-01: 兑换码级规则按 rule_id 覆盖全局（作用域合并）", "passed": passed }

## TC-RULE-S4-02: negate（NOT 单规则取反）
static func _test_negate_rule() -> Dictionary:
	var rules := {
		"combinator": "AND",
		"rules": [
			{ "rule_id": "not_vip_only", "metric_key": "is_vip", "operator": "eq", "value": true, "negate": true }
		]
	}
	var not_vip: bool = bool(CDKeyEligibilityRuleEngine.evaluate({ "is_vip": false }, rules).get("allowed", false))
	var vip: bool = bool(CDKeyEligibilityRuleEngine.evaluate({ "is_vip": true }, rules).get("allowed", false))
	var passed: Variant = not_vip == true and vip == false
	return { "test": "TC-RULE-S4-02: negate 单规则取反（NOT 语义）", "passed": passed }

## TC-RULE-S4-03: 运行时指标注入无跨次残留（纯函数）
static func _test_runtime_metrics_no_residue() -> Dictionary:
	var first_outcome := CDKeyEligibilityRuleEngine.evaluate({ "accumulated_play_seconds": 100 }, GLOBAL_RULES)
	var second_outcome := CDKeyEligibilityRuleEngine.evaluate({ "accumulated_play_seconds": 7200, "character_level_metric": 10 }, GLOBAL_RULES)
	var third_outcome := CDKeyEligibilityRuleEngine.evaluate({ "accumulated_play_seconds": 7200, "character_level_metric": 10 }, GLOBAL_RULES)
	var passed: Variant = (not first_outcome.get("allowed", true)) and second_outcome.get("allowed", false) \
		and String(second_outcome.get("failed_rule_id", "x")) == "" and String(third_outcome.get("failed_rule_id", "y")) == ""
	return { "test": "TC-RULE-S4-03: 运行时指标注入纯函数无跨次残留（两次同输入同结果）", "passed": passed }

## TC-RULE-S4-04: 非法规则配置受控失败（未知 operator/缺指标）
static func _test_invalid_rule_rejected() -> Dictionary:
	var bad_operator := CDKeyEligibilityRuleEngine.evaluate(
		{ "m": 1 },
		{ "combinator": "AND", "rules": [{ "rule_id": "r1", "metric_key": "m", "operator": "evil", "value": 0 }] }
	)
	var missing_metric := CDKeyEligibilityRuleEngine.evaluate(
		{},
		{ "combinator": "AND", "rules": [{ "rule_id": "r2", "metric_key": "not_provided", "operator": "gte", "value": 1 }] }
	)
	var passed: Variant = (not bad_operator.get("allowed", true)) and (not missing_metric.get("allowed", true))
	return { "test": "TC-RULE-S4-04: 非法规则/缺指标受控判定失败", "passed": passed }

## TC-RULE-S5-05: 无规则配置默认允许
static func _test_no_rules_default_allowed() -> Dictionary:
	var empty := CDKeyEligibilityRuleEngine.evaluate({}, { "combinator": "AND", "rules": [] })
	var no_rules := CDKeyEligibilityRuleEngine.evaluate({}, {})
	var passed: Variant = empty.get("allowed", false) and no_rules.get("allowed", false)
	return { "test": "TC-RULE-S4-05: 无规则配置默认允许（显式默认行为）", "passed": passed }
