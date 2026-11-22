# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/quest_causality/causality_dag_solver.gd
# 架构定位: Headless Discrete Solver / Numerical Calculator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: inventory | 配置: config/domains/quest.json
# | 信号: EventBus 领域广播
# 职责说明: 状态事实评估、因果 DAG 路径判定 (强攻/隐匿/外交/黑市)
# 退出语义与设计依据: 业务域第一性原理 / 架构设计规范
# ==============================================================================

## CausalityDAGSolver：Headless Discrete Solver / Numerical Calculator
class_name CausalityDAGSolver extends RefCounted

## 评估任务完成条件与阶段性因果状态
static func evaluate_quest_completion(
	quest: QuestCausalityAggregate,
	world_state_facts: Dictionary
) -> Dictionary:
	# 0. 图结构校验：空路径/重复节点/未知节点引用 → QUEST_GRAPH_INVALID，
	#    非法图不改变任务完成标记（不得通过空路径或残留 is_completed 直接完成任务）
	var graph_error_code := _validate_graph(quest)
	if not graph_error_code.is_empty():
		return {"is_completed": quest.is_quest_finished, "solution_type": "", "code": graph_error_code}

	# 1. 评估各个因果节点是否达成
	_evaluate_objective_nodes(quest.objective_nodes, world_state_facts)

	# 2. 检查多手段路径 (只要有一条完整路径满足，即判定达成)
	var satisfied_path_type := ""
	for path in quest.solution_paths:
		var path_evaluation := _evaluate_solution_path(path, quest.objective_nodes)
		if path_evaluation.get("satisfied", false):
			satisfied_path_type = str(path_evaluation.get("solution_type", ""))
			quest.is_quest_finished = true
			break

	return {
		"is_completed": quest.is_quest_finished,
		"solution_type": satisfied_path_type,
		"code": ""
	}

## 根据当前世界状态事实表刷新各目标节点的完成状态
static func _evaluate_objective_nodes(objective_nodes: Dictionary, world_state_facts: Dictionary) -> void:
	for node_id in objective_nodes:
		var node: QuestObjectiveNode = objective_nodes[node_id]
		if world_state_facts.has(node.target_state_key):
			var current_value: Variant = world_state_facts[node.target_state_key]
			if current_value == node.required_value:
				node.is_completed = true

## 校验单条解谜路径上的所有目标节点是否全部完成并返回末端解法类型
static func _evaluate_solution_path(path: Array, objective_nodes: Dictionary) -> Dictionary:
	var last_type := ""
	for node_id in path:
		if not objective_nodes.has(node_id) or not objective_nodes[node_id].is_completed:
			return {"satisfied": false, "solution_type": ""}
		last_type = objective_nodes[node_id].solution_type
	return {"satisfied": true, "solution_type": last_type}

## 任务图结构校验：solution_paths 每条路径非空、节点全部已登记且无重复节点。
## 返回空串表示通过；否则返回错误码（QUEST_GRAPH_INVALID 等）。
static func _validate_graph(quest: QuestCausalityAggregate) -> String:
	for path in quest.solution_paths:
		if not _validate_single_path(path, quest.objective_nodes):
			return "QUEST_GRAPH_INVALID"
	return ""

## 校验单条任务路径非空、无重复且全部引用已登记目标节点
static func _validate_single_path(path: Array, objective_nodes: Dictionary) -> bool:
	if path.is_empty():
		return false # 空路径不得视为成功
	var seen := {}
	for node_id in path:
		if not objective_nodes.has(node_id):
			return false # 未知节点引用
		if seen.has(node_id):
			return false # 路径重复节点
		seen[node_id] = true
	return true
