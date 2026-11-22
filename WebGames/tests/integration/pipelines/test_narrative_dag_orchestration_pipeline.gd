# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_narrative_dag_orchestration_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 验证 DAG 静态拓扑排序、循环依赖环拦截、汇聚等待、条件分支、多角色路由与全生命周期流转
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 卡拉尔世界引擎 (Kalar World Engine) - 通用剧情因果 DAG
# 编排与多角色差异化序章测试套件
# ==============================================================================

## TestNarrativeDagOrchestrationPipeline：验证 DAG 静态拓扑排序、循环依赖环拦截、汇聚等待、条件分支、多角色路由与全生命周期流转
class_name TestNarrativeDagOrchestrationPipeline
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	results.append(_test_dag_topological_sort_validity())
	results.append(_test_dag_cycle_detection_guard())
	results.append(_test_convergence_join_synchronization())
	results.append(_test_conditional_branching_path())
	results.append(_test_multi_race_dag_routing())
	results.append(_test_full_lifecycle_creation_to_dag_completion())
	# 审查修复验证：R1 权重仲裁单选 + R2 悬挂告警
	results.append(_test_branch_arbitration_and_hanging_detection())
	# 审查修复验证：R3 全字段装配 + R4 路由单源 + O1 校验守卫
	results.append(_test_registry_full_assembly_and_validator_guards())

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	var passed_count := 0
	for case_outcome in results:
		if bool(case_outcome.get("passed", false)):
			passed_count += 1

	return {
		"domain": "通用剧情因果 DAG 编排与多角色差异化序章",
		"all_passed": passed_count == results.size(),
		"total": results.size(),
		"passed": passed_count,
		"results": results
	}

## TC-DAG-01: DAG 静态拓扑排序与结构合法性
static func _test_dag_topological_sort_validity() -> Dictionary:
	var group_entry := NarrativeDAGGraphDTO.new("TEST_GRAPH_VALID")
	group_entry.entry_node_id = "N1"
	group_entry.terminal_node_id = "N3"

	var first_node := NarrativeDAGNode.new("N1", NarrativeDAGNode.NodeType.START_ENTRY, "key.n1")
	var second_node := NarrativeDAGNode.new("N2", NarrativeDAGNode.NodeType.STANDARD_STEP, "key.n2")
	var local_entry := NarrativeDAGNode.new("N3", NarrativeDAGNode.NodeType.TERMINAL_EXIT, "key.n3")
	group_entry.add_node(first_node)
	group_entry.add_node(second_node)
	group_entry.add_node(local_entry)

	group_entry.add_edge(NarrativeDAGEdge.new("N1", "N2"))
	group_entry.add_edge(NarrativeDAGEdge.new("N2", "N3"))

	var call_outcome := CausalityDagValidator.validate_graph(group_entry)
	var passed: bool = bool(call_outcome.get("is_valid", false)) and int(call_outcome.get("sorted_node_count", 0)) == 3
	return { "test": "TC-DAG-01: DAG 静态拓扑排序与结构合法性", "passed": passed }

## TC-DAG-02: 拓扑环依赖与死锁环 100% 拦截
static func _test_dag_cycle_detection_guard() -> Dictionary:
	var group_entry := NarrativeDAGGraphDTO.new("TEST_GRAPH_CYCLIC")
	group_entry.entry_node_id = "A"
	group_entry.terminal_node_id = "C"

	var local_entry := NarrativeDAGNode.new("A", NarrativeDAGNode.NodeType.START_ENTRY)
	var next_nb := NarrativeDAGNode.new("B", NarrativeDAGNode.NodeType.STANDARD_STEP)
	var next_nc := NarrativeDAGNode.new("C", NarrativeDAGNode.NodeType.STANDARD_STEP)
	group_entry.add_node(local_entry)
	group_entry.add_node(next_nb)
	group_entry.add_node(next_nc)

	# 构造恶意循环依赖: A -> B -> C -> A
	group_entry.add_edge(NarrativeDAGEdge.new("A", "B"))
	group_entry.add_edge(NarrativeDAGEdge.new("B", "C"))
	group_entry.add_edge(NarrativeDAGEdge.new("C", "A"))

	var call_outcome := CausalityDagValidator.validate_graph(group_entry)
	var is_valid: bool = bool(call_outcome.get("is_valid", false))
	var error_code: String = str(call_outcome.get("error_code", ""))

	var passed: bool = (not is_valid) and (error_code == "CYCLE_DETECTED")
	return { "test": "TC-DAG-02: 拓扑环依赖与死锁环 100% 拦截", "passed": passed }

## TC-DAG-03: 汇聚节点依赖等待与条件同步激活
static func _test_convergence_join_synchronization() -> Dictionary:
	var group_entry := NarrativeDAGGraphDTO.new("TEST_GRAPH_JOIN")
	group_entry.entry_node_id = "START"
	group_entry.terminal_node_id = "JOIN"

	var node_start := NarrativeDAGNode.new("START", NarrativeDAGNode.NodeType.PARALLEL_FORK)
	var node_left := NarrativeDAGNode.new("BRANCH_L", NarrativeDAGNode.NodeType.STANDARD_STEP)
	var node_right := NarrativeDAGNode.new("BRANCH_R", NarrativeDAGNode.NodeType.STANDARD_STEP)
	var node_join := NarrativeDAGNode.new("JOIN", NarrativeDAGNode.NodeType.TERMINAL_EXIT)
	node_join.required_prerequisites = ["BRANCH_L", "BRANCH_R"]

	group_entry.add_node(node_start)
	group_entry.add_node(node_left)
	group_entry.add_node(node_right)
	group_entry.add_node(node_join)

	group_entry.add_edge(NarrativeDAGEdge.new("START", "BRANCH_L"))
	group_entry.add_edge(NarrativeDAGEdge.new("START", "BRANCH_R"))
	group_entry.add_edge(NarrativeDAGEdge.new("BRANCH_L", "JOIN"))
	group_entry.add_edge(NarrativeDAGEdge.new("BRANCH_R", "JOIN"))

	var engine := NarrativeDagExecutionEngine.new()
	var init_outcome := engine.initialize_with_graph(group_entry)
	if not init_outcome.get("success", false):
		return { "test": "TC-DAG-03: 汇聚节点依赖等待与条件同步激活", "passed": false }

	# 1. 推进 START -> 派生 BRANCH_L 与 BRANCH_R 均处于激活态
	var step1 := engine.execute_node_action("START")
	var active1: Array = step1.get("active_nodes", [])
	var parallel_passed: bool = active1.has("BRANCH_L") and active1.has("BRANCH_R") and not active1.has("JOIN")

	# 2. 仅推进 BRANCH_L -> JOIN 仍缺 BRANCH_R，不可激活
	var step2 := engine.execute_node_action("BRANCH_L")
	var active2: Array = step2.get("active_nodes", [])
	var wait_passed: bool = active2.has("BRANCH_R") and not active2.has("JOIN")

	# 3. 推进 BRANCH_R -> 汇聚前置全部就绪，JOIN 节点激活
	var step3 := engine.execute_node_action("BRANCH_R")
	var active3: Array = step3.get("active_nodes", [])
	var join_activated: bool = active3.has("JOIN")

	# 4. 执行 JOIN -> 终态完结
	var step4 := engine.execute_node_action("JOIN")
	var completed: bool = engine.is_terminated and step4.get("status", "") == "TERMINATED"

	var passed: bool = parallel_passed and wait_passed and join_activated and completed
	return { "test": "TC-DAG-03: 汇聚节点依赖等待与条件同步激活", "passed": passed }

## TC-DAG-04: 条件分支动态选择与路径分流
static func _test_conditional_branching_path() -> Dictionary:
	var group_entry := NarrativeDAGGraphDTO.new("TEST_GRAPH_BRANCH")
	group_entry.entry_node_id = "CHOICE_NODE"
	group_entry.terminal_node_id = "TERMINAL"

	var node_choice := NarrativeDAGNode.new("CHOICE_NODE", NarrativeDAGNode.NodeType.BRANCH_CHOICE)
	var node_path_first := NarrativeDAGNode.new("PATH_A", NarrativeDAGNode.NodeType.STANDARD_STEP)
	var node_path_second := NarrativeDAGNode.new("PATH_B", NarrativeDAGNode.NodeType.STANDARD_STEP)
	var node_term := NarrativeDAGNode.new("TERMINAL", NarrativeDAGNode.NodeType.TERMINAL_EXIT)

	group_entry.add_node(node_choice)
	group_entry.add_node(node_path_first)
	group_entry.add_node(node_path_second)
	group_entry.add_node(node_term)

	# 条件分支: 选 OPTION_A 走 PATH_A, 选 OPTION_B 走 PATH_B
	group_entry.add_edge(NarrativeDAGEdge.new("CHOICE_NODE", "PATH_A", { "kind": "CHOICE_MATCH", "val": "OPTION_A" }))
	group_entry.add_edge(NarrativeDAGEdge.new("CHOICE_NODE", "PATH_B", { "kind": "CHOICE_MATCH", "val": "OPTION_B" }))
	group_entry.add_edge(NarrativeDAGEdge.new("PATH_A", "TERMINAL"))
	group_entry.add_edge(NarrativeDAGEdge.new("PATH_B", "TERMINAL"))

	var engine := NarrativeDagExecutionEngine.new()
	engine.initialize_with_graph(group_entry)

	# 传入动作载荷: 选择了 OPTION_B
	var step := engine.execute_node_action("CHOICE_NODE", { "selected_choice": "OPTION_B" })
	var active_nodes: Array = step.get("active_nodes", [])

	var passed: bool = active_nodes.has("PATH_B") and (not active_nodes.has("PATH_A"))
	return { "test": "TC-DAG-04: 条件分支动态选择与路径分流", "passed": passed }

## TC-DAG-05: 角色种族差异化序章配置路由
static func _test_multi_race_dag_routing() -> Dictionary:
	var elf_dag := PrologueDagRegistry.resolve_prologue_dag("ELF")
	var human_dag := PrologueDagRegistry.resolve_prologue_dag("HUMAN")
	var unknown_dag := PrologueDagRegistry.resolve_prologue_dag("UNKNOWN_RACE")

	var elf_passed: bool = (elf_dag != null) and (elf_dag.graph_id == "DAG_PROLOGUE_ELF_SANCTUARY") \
		and (elf_dag.entry_node_id == "NODE_AWAKEN_GROVE")
	var human_passed: bool = (human_dag != null) and (human_dag.graph_id == "DAG_PROLOGUE_HUMAN_CAPITAL") \
		and (human_dag.entry_node_id == "NODE_AWAKEN_PLAZA")
	var fallback_passed: bool = (unknown_dag != null) and (unknown_dag.graph_id == "DAG_PROLOGUE_HUMAN_CAPITAL")

	var passed: bool = elf_passed and human_passed and fallback_passed
	return { "test": "TC-DAG-05: 角色种族差异化序章配置路由", "passed": passed }

## TC-DAG-06: 创角到序章 DAG 完结全生命周期流转
static func _test_full_lifecycle_creation_to_dag_completion() -> Dictionary:
	var dag := PrologueDagRegistry.get_graph_by_id("DAG_PROLOGUE_HUMAN_CAPITAL")
	if dag == null:
		return { "test": "TC-DAG-06: 创角到序章 DAG 完结全生命周期流转", "passed": false }

	var bus := EventBusCore.get_instance()
	var seen_events: Array[String] = []
	var on_domain_event: Variant = func(event_packet: EventPacket) -> void:
		var world_entry: Dictionary = event_packet.payload_data if event_packet.payload_data is Dictionary else {}
		seen_events.append(str(world_entry.get("channel", "")))

	var session_token := bus.on_channel(EventChannelDefinition.DOMAIN_EVENT_GENERIC, on_domain_event)

	var engine := NarrativeDagExecutionEngine.new()
	var init_outcome := engine.initialize_with_graph(dag, { "character_name": "艾隆" })
	var init_passed: bool = bool(init_outcome.get("success", false))

	# 依次推进: NODE_AWAKEN_PLAZA -> NODE_BRANCH_EXPLORE -> NODE_TALK_GUARD -> NODE_DEPART_WORLD
	var first_state := engine.execute_node_action("NODE_AWAKEN_PLAZA")
	var second_state := engine.execute_node_action("NODE_BRANCH_EXPLORE")
	var third_state := engine.execute_node_action("NODE_TALK_GUARD")
	var fourth_state := engine.execute_node_action("NODE_DEPART_WORLD")

	session_token.unbind()

	var completed_passed: bool = engine.is_terminated and fourth_state.get("status", "") == "TERMINATED"
	var events_passed: bool = seen_events.has("narrative.dag.node_activated") \
		and seen_events.has("narrative.dag.node_completed") \
		and seen_events.has("narrative.dag.completed")

	var passed: bool = init_passed and first_state.get("success", false) and second_state.get("success", false) \
		and third_state.get("success", false) and completed_passed and events_passed
	return { "test": "TC-DAG-06: 创角到序章 DAG 完结全生命周期流转", "passed": passed }


## TC-DAG-07: 审查修复 R1 分支权重仲裁单选 + R2 悬挂死路显式告警
static func _test_branch_arbitration_and_hanging_detection() -> Dictionary:
	# --- R1 场景：BRANCH_CHOICE 两条重叠无条件出边（低权重在前）---
	var group_entry := NarrativeDAGGraphDTO.new("TEST_GRAPH_ARBITRATION")
	group_entry.entry_node_id = "CH"
	group_entry.terminal_node_id = "TERM_HIGH"
	var node_channel := NarrativeDAGNode.new("CH", NarrativeDAGNode.NodeType.BRANCH_CHOICE)
	var node_low := NarrativeDAGNode.new("PATH_LOW", NarrativeDAGNode.NodeType.STANDARD_STEP)
	var node_high := NarrativeDAGNode.new("PATH_HIGH", NarrativeDAGNode.NodeType.STANDARD_STEP)
	var node_term_high := NarrativeDAGNode.new("TERM_HIGH", NarrativeDAGNode.NodeType.TERMINAL_EXIT)
	group_entry.add_node(node_channel)
	group_entry.add_node(node_low)
	group_entry.add_node(node_high)
	group_entry.add_node(node_term_high)
	# 两条边条件均为空（重叠命中）：低权 10 在前、高权 90 在后
	group_entry.add_edge(NarrativeDAGEdge.new("CH", "PATH_LOW", {}, 10))
	group_entry.add_edge(NarrativeDAGEdge.new("CH", "PATH_HIGH", {}, 90))
	group_entry.add_edge(NarrativeDAGEdge.new("PATH_LOW", "TERM_HIGH"))
	group_entry.add_edge(NarrativeDAGEdge.new("PATH_HIGH", "TERM_HIGH"))

	var engine := NarrativeDagExecutionEngine.new()
	var init_case := engine.initialize_with_graph(group_entry)
	var step := engine.execute_node_action("CH")
	var active: Array = step.get("active_nodes", [])
	var arbitration_passed: bool = bool(init_case.get("success", false)) \
		and active.has("PATH_HIGH") and (not active.has("PATH_LOW"))

	# --- R2 场景：运行时条件致下游零激活且非终态 → 悬挂显式告警 ---
	# （图静态可达通过 O1 校验；执行时不满足分支条件 → 无路可走 → HANGING）
	var second_gateway := NarrativeDAGGraphDTO.new("TEST_GRAPH_HANGING")
	second_gateway.entry_node_id = "START"
	second_gateway.terminal_node_id = "TERM"
	var node_start := NarrativeDAGNode.new("START", NarrativeDAGNode.NodeType.STANDARD_STEP)
	var node_dead := NarrativeDAGNode.new("CH_DEAD", NarrativeDAGNode.NodeType.BRANCH_CHOICE)
	var node_term := NarrativeDAGNode.new("TERM", NarrativeDAGNode.NodeType.TERMINAL_EXIT)
	second_gateway.add_node(node_start)
	second_gateway.add_node(node_dead)
	second_gateway.add_node(node_term)
	second_gateway.add_edge(NarrativeDAGEdge.new("START", "CH_DEAD"))
	# CH_DEAD 出边需 CHOICE_MATCH=REQUIRED_CHOICE；执行时不提供 → 零激活 → 悬挂
	second_gateway.add_edge(NarrativeDAGEdge.new("CH_DEAD", "TERM", { "kind": "CHOICE_MATCH", "val": "REQUIRED_CHOICE" }))
	var engine2 := NarrativeDagExecutionEngine.new()
	var init2 := engine2.initialize_with_graph(second_gateway)
	var first_state := engine2.execute_node_action("START")
	var second_state := engine2.execute_node_action("CH_DEAD")
	var hanging_passed: bool = bool(init2.get("success", false)) \
		and bool(first_state.get("success", false)) \
		and (not second_state.get("success", true)) \
		and second_state.get("error_code", "") == "HANGING_NO_EXIT"

	var passed := arbitration_passed and hanging_passed
	return { "test": "TC-DAG-07: 分支权重仲裁单选防重叠 + 悬挂死路显式告警", "passed": passed }


## TC-DAG-08: 审查修复 R3 全字段装配 + R4 路由配置单源 + O1 校验守卫
static func _test_registry_full_assembly_and_validator_guards() -> Dictionary:
	# --- R3：registry 全字段装配（mutations_on_complete 从配置词条装配生效）---
	var human_dag := PrologueDagRegistry.get_graph_by_id("DAG_PROLOGUE_HUMAN_CAPITAL")
	var term_node: NarrativeDAGNode = null
	if human_dag != null:
		term_node = human_dag.nodes.get(human_dag.terminal_node_id, null)
	var mutations: Array = []
	if term_node != null:
		mutations = term_node.mutations_on_complete
	var assembly_passed: bool = human_dag != null and term_node != null \
		and not mutations.is_empty() \
		and str(mutations[0].get("type", "")) == "PrologueCompleted"

	# --- R4：默认 DAG 由配置 is_default 规则驱动（未知种族回退 HUMAN_CAPITAL）---
	var unknown_dag := PrologueDagRegistry.resolve_prologue_dag("UNKNOWN_RACE")
	var routing_passed: bool = unknown_dag != null and unknown_dag.graph_id == "DAG_PROLOGUE_HUMAN_CAPITAL"

	# --- O1：终态缺失 + 不可达非可选节点分别被校验器拦截 ---
	var group_bad_term := NarrativeDAGGraphDTO.new("TEST_BAD_TERMINAL")
	group_bad_term.entry_node_id = "A"
	group_bad_term.terminal_node_id = "GHOST"  # 声明的终态不存在于图中
	var node_first := NarrativeDAGNode.new("A", NarrativeDAGNode.NodeType.START_ENTRY)
	group_bad_term.add_node(node_first)
	var bad_term_outcome := CausalityDagValidator.validate_graph(group_bad_term)
	var o1_term_passed: bool = (not bad_term_outcome.get("is_valid", true)) \
		and bad_term_outcome.get("error_code", "") == "INVALID_TERMINAL_NODE"

	var group_iso := NarrativeDAGGraphDTO.new("TEST_ISOLATED")
	group_iso.entry_node_id = "A"
	group_iso.terminal_node_id = "B"
	var node_iso_first := NarrativeDAGNode.new("A", NarrativeDAGNode.NodeType.START_ENTRY)
	var node_iso_second := NarrativeDAGNode.new("B", NarrativeDAGNode.NodeType.TERMINAL_EXIT)
	var node_iso_candidate := NarrativeDAGNode.new("C", NarrativeDAGNode.NodeType.STANDARD_STEP)  # 孤立不可达
	group_iso.add_node(node_iso_first)
	group_iso.add_node(node_iso_second)
	group_iso.add_node(node_iso_candidate)
	group_iso.add_edge(NarrativeDAGEdge.new("A", "B"))
	var iso_outcome := CausalityDagValidator.validate_graph(group_iso)
	var o1_reach_passed: bool = (not iso_outcome.get("is_valid", true)) \
		and iso_outcome.get("error_code", "") == "UNREACHABLE_NODE"

	var passed := assembly_passed and routing_passed and o1_term_passed and o1_reach_passed
	return { "test": "TC-DAG-08: registry 全字段装配 + 路由配置单源 + 校验器守卫", "passed": passed }
