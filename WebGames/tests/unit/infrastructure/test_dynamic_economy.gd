# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_dynamic_economy.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 单元测试：动态市场经济与交易体系
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_dynamic_economy 测试契约
# ==============================================================================

## TestDynamicEconomyDomain：单元测试：动态市场经济与交易体系
class_name TestDynamicEconomyDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "动态市场经济与交易体系验收"

	results.append(_test_time_evolution())
	results.append(_test_volume_feedback())
	results.append(_test_change_rate_cap())
	results.append(_test_static_path_unchanged())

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

## TC-ECON-S4-01: 世界时间演化（同商品不同 tick 报价不同且非固定值）
static func _test_time_evolution() -> Dictionary:
	var first_candidate := _build_commodity()
	var second_candidate := _build_commodity()
	var path_tick5 := MarketElasticityAndTradingSolver.calculate_market_price(first_candidate, 5)
	var path_tick17 := MarketElasticityAndTradingSolver.calculate_market_price(second_candidate, 17)
	var path_tick5_again := MarketElasticityAndTradingSolver.calculate_market_price(_build_commodity(), 5)
	# 同 tick 同状态确定性一致；不同 tick 报价演化
	var passed: Variant = path_tick5 == path_tick5_again and path_tick5 != path_tick17
	return { "test": "TC-ECON-S4-01: 价格随世界时间演化（确定性且非固定值）", "passed": passed, "price_tick5": path_tick5, "price_tick17": path_tick17 }

## TC-ECON-S4-02: 成交量反馈（成交量变化反向影响报价）
static func _test_volume_feedback() -> Dictionary:
	var low_vol := _build_commodity()
	var high_vol := _build_commodity()
	high_vol.accumulated_volume = high_vol.supply_units * 5.0  # 大量成交 → 需求反馈推价
	var path_low := MarketElasticityAndTradingSolver.calculate_market_price(low_vol, 10)
	var path_high := MarketElasticityAndTradingSolver.calculate_market_price(high_vol, 10)
	var passed: Variant = path_high != path_low
	return { "test": "TC-ECON-S4-02: 成交量反馈影响报价（市场供需反馈）", "passed": passed, "p_low": path_low, "p_high": path_high }

## TC-ECON-S4-03: 单轮变化率上限（极端波动抑制——报价有界）
static func _test_change_rate_cap() -> Dictionary:
	var candidate_entry := _build_commodity()
	# 首次定价（无 last_price——无上限约束）
	var first := MarketElasticityAndTradingSolver.calculate_market_price(candidate_entry, 3)
	# 极端需求冲击后再次定价——变化率不得超过上次价 ± rate_max(0.25)
	candidate_entry.demand_units = candidate_entry.supply_units * 50.0
	var second := MarketElasticityAndTradingSolver.calculate_market_price(candidate_entry, 4)
	var rate: float = abs(float(second - first)) / float(first)
	# 容忍度含 int(round) 边界（±1 价）；无变化率上限时 rate 将高达 ~390%——本断言验证上限真实生效
	var passed: Variant = rate <= 0.25 + 0.01
	return { "test": "TC-ECON-S4-03: 单轮变化率上限（极端波动抑制有界）", "passed": passed, "first": first, "second": second, "rate": rate }

## TC-ECON-S4-07: 静态路径零回归（world_tick 缺省 = 既有弹性定价不变）
static func _test_static_path_unchanged() -> Dictionary:
	var candidate_entry := _build_commodity()
	var static_price := MarketElasticityAndTradingSolver.calculate_market_price(candidate_entry)
	# base_price 100 × clamp(1 + 0.5×(50-50)/50) = 100
	var passed: Variant = static_price == 100
	return { "test": "TC-ECON-S4-07: 静态路径零回归（world_tick=0 保持既有弹性定价）", "passed": passed }

static func _build_commodity() -> TownMarketCommodity:
	var candidate_entry := TownMarketCommodity.new()
	candidate_entry.item_id = "TEST_ORE"
	candidate_entry.base_price = 100
	candidate_entry.supply_units = 50.0
	candidate_entry.demand_units = 50.0
	candidate_entry.elasticity_coef = 0.5
	return candidate_entry
