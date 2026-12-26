# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_sovereignty_realm.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 13 身份爵位与主权建国 (Sovereignty & Realm Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_sovereignty_realm 测试契约
# ==============================================================================

## TestSovereigntyDomain：单元测试：领域 13 身份爵位与主权建国 (Sovereignty & Realm Tests)
class_name TestSovereigntyDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results := []
	results.append(test_nation_realm_entity())
	results.append(test_knighthood_promotion_solver())
	results.append(test_sovereignty_founding_and_palace_coup())
	results.append(test_stability_monotonic_no_rise())

	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return { "domain": "Domain 13: 身份爵位与主权建国", "all_passed": all_passed, "results": results }

## 执行测试断言：test_nation_realm_entity
static func test_nation_realm_entity() -> Dictionary:
	var nation := NationRealmAggregate.new()
	nation.nation_id = "NATION_EMPIRE"
	var text_sample = nation.serialize()
	var passed: Variant = (text_sample.nation_id == "NATION_EMPIRE") and (nation.stability_percent == 85.0)
	return { "test": "TC-SOV-01: 动态主权国家聚合实体构造", "passed": passed }

## 执行测试断言：test_knighthood_promotion_solver
static func test_knighthood_promotion_solver() -> Dictionary:
	var title_knight = SovereigntyAndFeoffmentSolver.evaluate_knighthood_promotion(60.0, 150.0)
	var title_duke = SovereigntyAndFeoffmentSolver.evaluate_knighthood_promotion(6000.0, 15000.0)
	var passed: Variant = (title_knight == KnighthoodTitle.TitleRank.KNIGHT) and (title_duke == KnighthoodTitle.TitleRank.DUKE)
	return { "test": "TC-SOV-02: 战功与声望驱动男爵/公爵爵位动态晋升", "passed": passed, "knight": title_knight, "duke": title_duke }

## 执行测试断言：test_sovereignty_founding_and_palace_coup
static func test_sovereignty_founding_and_palace_coup() -> Dictionary:
	var new_nation = NationSovereigntyAndCoupFSM.establish_new_sovereign_nation("PLAYER_01", "自由联邦", ["TOWN_1", "TOWN_2"])
	var coup_outcome = NationSovereigntyAndCoupFSM.execute_palace_coup(new_nation, "USURPER_01", 1.0)
	var passed: Variant = (new_nation.territory_town_ids.size() == 2) and coup_outcome.success and (new_nation.sovereign_ruler_id == "USURPER_01")
	return { "test": "TC-SOV-03: 荒原建国与宫廷政变全域蝴蝶效应震荡", "passed": passed, "coup": coup_outcome }

## 执行测试断言：test_stability_monotonic_no_rise
static func test_stability_monotonic_no_rise() -> Dictionary:
	# 政变稳定性单调不升（Inv-ON-3）：
	# 防止原本低于 failure_floor 的稳定性因失败政变被抬升至下限（例如 20 -> 40）
	var low := NationRealmAggregate.new()
	low.stability_percent = 20.0 # 低于 failure_floor=40
	NationSovereigntyAndCoupFSM.execute_palace_coup(low, "USURPER", 0.0) # 必失败
	var low_passed: Variant = is_equal_approx(low.stability_percent, 20.0) # 不抬升

	var high := NationRealmAggregate.new()
	high.stability_percent = 60.0
	NationSovereigntyAndCoupFSM.execute_palace_coup(high, "USURPER", 0.0)
	var high_passed: Variant = is_equal_approx(high.stability_percent, 45.0) # 60-15 正常下跌

	var suc := NationRealmAggregate.new()
	suc.stability_percent = 100.0
	NationSovereigntyAndCoupFSM.execute_palace_coup(suc, "USURPER", 1.0) # 必成功
	var suc_passed: Variant = is_equal_approx(suc.stability_percent, 65.0) # 100-35 正常下跌

	var passed: Variant = low_passed and high_passed and suc_passed
	return { "test": "TC-SOV-04: 政变稳定性单调不升（低于下限不抬升、跌幅止于下限）", "passed": passed }
