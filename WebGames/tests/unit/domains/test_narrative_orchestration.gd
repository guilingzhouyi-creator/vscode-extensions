# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_narrative_orchestration.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 35 剧情因果事件系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_narrative_orchestration 测试契约
# ==============================================================================

## TestNarrativeOrchestrationDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 35 剧情因果事件系统单元测试
class_name TestNarrativeOrchestrationDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 35: 全域因果剧情流与编年史引擎"

	results.append(_test_ast_condition_composite_evaluation())
	results.append(_test_priority_weight_arbitration())
	results.append(_test_chronicle_deterministic_hash_logging())

	# 通用剧情因果 DAG 编排引擎与多角色差异化拓扑测试
	var dag_pipeline_outcome := TestNarrativeDagOrchestrationPipeline.run_all_tests()
	results.append_array(dag_pipeline_outcome.get("results", []))

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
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

static func _test_ast_condition_composite_evaluation() -> Dictionary:
	# 复合条件: (TOWN == "TOWN_VALAN" AND MIN_LEVEL >= 10) OR (REPUTATION >= 1000)
	var ast := {
		"type": "OR",
		"conditions": [
			{
				"type": "AND",
				"conditions": [
					{ "kind": "TOWN_EQUALS", "val": "TOWN_VALAN" },
					{ "kind": "MIN_LEVEL", "val": 10 }
				]
			},
			{
				"kind": "REPUTATION_GREATER",
				"faction": "TEMPLE_OF_LIGHT",
				"val": 1000
			}
		]
	}

	var context_match_n1 := { "town_id": "TOWN_VALAN", "character_level": 12, "reputations": {} }
	var context_match_n2 := { "town_id": "TOWN_OTHER", "character_level": 1, "reputations": { "TEMPLE_OF_LIGHT": 1500 } }
	var context_mismatch := { "town_id": "TOWN_OTHER", "character_level": 5, "reputations": {} }

	var res1 = NarrativeCausalityOrchestrator.evaluate_ast_condition(ast, context_match_n1)
	var res2 = NarrativeCausalityOrchestrator.evaluate_ast_condition(ast, context_match_n2)
	var res3 = NarrativeCausalityOrchestrator.evaluate_ast_condition(ast, context_mismatch)

	var passed: Variant = res1 and res2 and (not res3)
	return {
		"test": "TC-NARRATIVE-01: 复杂布尔逻辑与多维世界上下文 AST 条件求值",
		"passed": passed
	}

static func _test_priority_weight_arbitration() -> Dictionary:
	var event_low := NarrativeEventAggregate.new("EVT_TOWN_RUMOR", "酒馆传闻", NarrativeEventAggregate.EventScopeTier.PERSONAL_ENCOUNTER, 50)
	var event_high := NarrativeEventAggregate.new("EVT_CALAMITY_COMET", "赤红彗星坠落", NarrativeEventAggregate.EventScopeTier.WORLD_HISTORICAL, 500)

	var events: Array[NarrativeEventAggregate] = [event_low, event_high]
	var session_context := {} # 无条件直接匹配

	var triggered = NarrativeCausalityOrchestrator.arbitrate_and_trigger(events, session_context, 1000)

	var passed: Variant = (triggered.size() == 2) and (triggered[0].event_id == "EVT_CALAMITY_COMET")
	return {
		"test": "TC-NARRATIVE-02: 多事件并发优先级权重精准仲裁",
		"passed": passed
	}

static func _test_chronicle_deterministic_hash_logging() -> Dictionary:
	var chronicle: Array[ChronicleLoggerPipeline.ChronicleEntryDTO] = []
	var event := NarrativeEventAggregate.new("EVT_FOUND_NATION", "瓦尔兰独立建国")

	var entry = ChronicleLoggerPipeline.log_chronicle_event(chronicle, event, 20260830, "玩家建立了第一座主权公国")

	var passed: Variant = (chronicle.size() == 1) and (entry.entry_hash.length() == 16) and (entry.event_id == "EVT_FOUND_NATION")
	return {
		"test": "TC-NARRATIVE-03: 确定性因果大事件哈希指纹与编年史落盘",
		"passed": passed
	}
