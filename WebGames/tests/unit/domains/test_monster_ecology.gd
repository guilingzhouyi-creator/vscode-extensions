# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_monster_ecology.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 8 怪物生态与多部位破坏 (Monster Ecology Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_monster_ecology 测试契约
# ==============================================================================

## TestMonsterDomain：单元测试：领域 8 怪物生态与多部位破坏 (Monster Ecology Tests)
class_name TestMonsterDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results := []
	results.append(test_monster_isomorphic_structure())
	results.append(test_part_destruction_and_ap_penalty())
	results.append(test_devour_evolution_and_overload())
	results.append(test_monster_ap_ai_decision())

	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return { "domain": "Domain 08: 怪物生态与多部位破坏", "all_passed": all_passed, "results": results }

## 执行测试断言：test_monster_isomorphic_structure
static func test_monster_isomorphic_structure() -> Dictionary:
	var matched_entry := MonsterAggregateEntity.new()
	matched_entry.monster_id = "DRAGON_01"
	var path_wing := MonsterBodyPart.new()
	path_wing.part_id = "WING"
	path_wing.durability_max = 50.0
	path_wing.durability_current = 50.0
	path_wing.ap_penalty_on_break = 3
	matched_entry.body_parts["WING"] = path_wing

	var passed: Variant = (matched_entry.physiology.get_level("STR") == 3) and matched_entry.body_parts.has("WING")
	return { "test": "TC-MON-01: 怪物微观生理同构（统一等级基准）与部位结构挂载", "passed": passed }

## 执行测试断言：test_part_destruction_and_ap_penalty
static func test_part_destruction_and_ap_penalty() -> Dictionary:
	var matched_entry := MonsterAggregateEntity.new()
	var path_wing := MonsterBodyPart.new()
	path_wing.part_id = "WING"
	path_wing.durability_current = 30.0
	path_wing.durability_max = 30.0
	path_wing.ap_penalty_on_break = 3
	matched_entry.body_parts["WING"] = path_wing

	var call_outcome = MonsterEcologySolver.apply_part_damage(matched_entry, "WING", 40.0)
	var passed: Variant = call_outcome.broken and (call_outcome.ap_penalty == 3) and (matched_entry.body_parts["WING"].is_severed)
	return { "test": "TC-MON-02: 龙翼破坏与独立AP惩罚判定", "passed": passed, "res": call_outcome }

## 执行测试断言：test_devour_evolution_and_overload
static func test_devour_evolution_and_overload() -> Dictionary:
	var matched_entry := MonsterAggregateEntity.new()
	matched_entry.physiology.set_level("CON", 3) # 统一等级：实际容纳上限 = 换算值 × 倍率
	var normal_evo = MonsterEcologySolver.evaluate_devour_evolution(matched_entry, 50.0, "FLAME_CORE")
	# 首次进化后 CON 升至 4 级（阈值 >607）：1000 远超阈值触发过载爆体
	var overload_evo = MonsterEcologySolver.evaluate_devour_evolution(matched_entry, 1000.0, "VOID_CORE")
	var passed: Variant = normal_evo.success and not overload_evo.success and (overload_evo.status == "OVERLOAD_EXPLOSION")
	return { "test": "TC-MON-03: 异兽基因同化与过载爆体律断言", "passed": passed, "evo": normal_evo }

## 执行测试断言：test_monster_ap_ai_decision
static func test_monster_ap_ai_decision() -> Dictionary:
	var matched_entry := MonsterAggregateEntity.new()
	var act_neg = SwarmResonanceAndAIFSM.evaluate_monster_ai_action(matched_entry, -4)
	var act_position = SwarmResonanceAndAIFSM.evaluate_monster_ai_action(matched_entry, 2)
	var passed: Variant = (act_neg == "BLOCK") and (act_position == "SLASH")
	return { "test": "TC-MON-04: 负AP状态下AI自适应防守发卡决策", "passed": passed, "neg": act_neg, "pos": act_position }
