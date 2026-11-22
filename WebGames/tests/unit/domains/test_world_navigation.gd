# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_world_navigation.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 3 七大洲阻抗寻路与城镇生态 (World Navigation Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_world_navigation 测试契约
# ==============================================================================

## TestWorldNavigationDomain：单元测试：领域 3 七大洲阻抗寻路与城镇生态 (World Navigation Tests)
class_name TestWorldNavigationDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results := []
	results.append(test_town_settlement_entity())
	results.append(test_impedance_astar_pathfinding())
	results.append(test_beast_swarm_risk())
	results.append(test_marching_ration_consumption())

	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return { "domain": "Domain 03: 七大洲阻抗寻路与城镇定居点", "all_passed": all_passed, "results": results }

## 执行测试断言：test_town_settlement_entity
static func test_town_settlement_entity() -> Dictionary:
	var town := TownSettlementAggregate.new()
	town.town_id = "TOWN_001"
	town.town_name = "苍穹王城"
	var text_sample = town.serialize()
	var passed: Variant = (text_sample.town_id == "TOWN_001") and (town.population_count == 5000)
	return { "test": "TC-WORLD-01: 城镇定居点实体构造与基础参数", "passed": passed }

## 执行测试断言：test_impedance_astar_pathfinding
static func test_impedance_astar_pathfinding() -> Dictionary:
	var node_start := WorldMapGraphNode.new()
	node_start.node_id = "A"
	node_start.terrain_type = "PLAINS"
	node_start.outgoing_edges = [
		{ "target_node_id": "B_SWAMP", "distance": 10.0 },
		{ "target_node_id": "C_PLAINS", "distance": 12.0 }
	]

	var node_swamp := WorldMapGraphNode.new()
	node_swamp.node_id = "B_SWAMP"
	node_swamp.terrain_type = "SWAMP" # 阻抗 2.5 -> cost 10 * 2.5 = 25
	node_swamp.outgoing_edges = [{ "target_node_id": "D_GOAL", "distance": 10.0 }]

	var node_plains := WorldMapGraphNode.new()
	node_plains.node_id = "C_PLAINS"
	node_plains.terrain_type = "PLAINS" # 阻抗 1.0 -> cost 12 * 1.0 = 12
	node_plains.outgoing_edges = [{ "target_node_id": "D_GOAL", "distance": 5.0 }]

	var node_goal := WorldMapGraphNode.new()
	node_goal.node_id = "D_GOAL"
	node_goal.terrain_type = "PLAINS"

	var map_nodes := { "A": node_start, "B_SWAMP": node_swamp, "C_PLAINS": node_plains, "D_GOAL": node_goal }
	var call_outcome = MapAndEcologySolver.solve_shortest_impedance_path("A", "D_GOAL", map_nodes)
	var passed: Variant = call_outcome.success and (call_outcome.path == ["A", "C_PLAINS", "D_GOAL"])
	return { "test": "TC-WORLD-02: 智能规避高阻抗沼泽选择平原最优路径", "passed": passed, "path": call_outcome.path }

## 执行测试断言：test_beast_swarm_risk
static func test_beast_swarm_risk() -> Dictionary:
	var low_risk = MapAndEcologySolver.evaluate_beast_swarm_risk(1.0, 90.0)
	var high_risk = MapAndEcologySolver.evaluate_beast_swarm_risk(3.5, 20.0)
	var passed: Variant = (low_risk < 0.1) and (high_risk > 0.6)
	return { "test": "TC-WORLD-03: 魔素畸变与治安崩溃双因素兽潮风险计算", "passed": passed, "low": low_risk, "high": high_risk }

## 执行测试断言：test_marching_ration_consumption
static func test_marching_ration_consumption() -> Dictionary:
	var party := WorldTravelAndSettlementFSM.MarchingParty.new()
	party.party_id = "TEST_PARTY_1"
	party.ration_units = 50.0
	var destination := WorldMapGraphNode.new()
	destination.node_id = "SWAMP_ZONE_1"
	destination.terrain_type = "SWAMP" # 阻抗 2.5
	var step = WorldTravelAndSettlementFSM.execute_marching_step(party, destination, 20.0)
	var passed: Variant = (step.travel_hours > 0) and (step.ration_consumed > 0.0) and not step.is_starving
	return { "test": "TC-WORLD-04: 沼泽地质阻抗行军时间与口粮损耗推进", "passed": passed, "consumed": step.ration_consumed }
