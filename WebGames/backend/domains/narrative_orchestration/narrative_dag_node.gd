# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/narrative_orchestration/narrative_dag_node.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/narrative_orchestration.json | 信号: EventBus 领域广播
# 职责说明: 剧情因果有向无环图节点实体，表达标准步进、条件分支、并行与汇聚
# 退出语义与设计依据: 业务域第一性原理 / 架构设计规范
# ==============================================================================

## NarrativeDAGNode：Domain Logic Component
class_name NarrativeDAGNode
extends RefCounted

enum NodeType {
	START_ENTRY = 0, ## 起始入口节点 (入度为 0)
	STANDARD_STEP = 1, ## 普通剧情步进节点 (单入单出)
	BRANCH_CHOICE = 2, ## 条件分支选择节点 (根据运行时条件选择出边)
	PARALLEL_FORK = 3, ## 并行分流节点 (同时激活多条下游分支)
	CONVERGENCE_JOIN = 4, ## 汇聚同步节点 (等待必要前置全部完成)
	TERMINAL_EXIT = 5 ## 终态退出节点 (出度为 0，标志剧情完结)
}

var node_id: String = ""
var node_type: int = NodeType.STANDARD_STEP
var narrative_key: String = ""
var inline_text: String = ""
var choices: Array[Dictionary] = []
var required_prerequisites: Array[String] = []
## 预留演进位：节点完成条件的结构化 AST（当前无求值器消费，仅供配置透传与未来
## 条件汇聚/动态解锁引擎使用——勿将运行逻辑依赖于此字段的求值结果）
var completion_condition_ast: Dictionary = {}
var mutations_on_complete: Array[Dictionary] = []
var cutscene_trigger: String = ""
var is_optional: bool = false

## 构造节点（ID/类型/叙事键默认装配）
func _init(initial_node_id: String = "", initial_node_type: int = NodeType.STANDARD_STEP, initial_narrative_key: String = "") -> void:
	node_id = initial_node_id
	node_type = initial_node_type
	narrative_key = initial_narrative_key


## 将配置字符串节点类型解析为枚举（配合全字段 from_dto 装配）
static func parse_node_type(type_name: String) -> int:
	match type_name:
		"START_ENTRY":
			return NodeType.START_ENTRY
		"BRANCH_CHOICE":
			return NodeType.BRANCH_CHOICE
		"PARALLEL_FORK":
			return NodeType.PARALLEL_FORK
		"CONVERGENCE_JOIN":
			return NodeType.CONVERGENCE_JOIN
		"TERMINAL_EXIT":
			return NodeType.TERMINAL_EXIT
		_:
			return NodeType.STANDARD_STEP

## 序列化节点为字典（前置/条件 AST/mutations 深拷贝）
func to_dto() -> Dictionary:
	return {
		"node_id": node_id,
		"node_type": node_type,
		"narrative_key": narrative_key,
		"inline_text": inline_text,
		"choices": choices.duplicate(true),
		"required_prerequisites": required_prerequisites.duplicate(),
		"completion_condition_ast": completion_condition_ast.duplicate(true),
		"mutations_on_complete": mutations_on_complete.duplicate(true),
		"cutscene_trigger": cutscene_trigger,
		"is_optional": is_optional
	}

## 从字典重建节点（node_type 支持字符串枚举或整型，空字典回退默认）
static func from_dto(serialized_payload: Dictionary) -> NarrativeDAGNode:
	var node := NarrativeDAGNode.new()
	if serialized_payload.is_empty():
		return node
	node.node_id = str(serialized_payload.get("node_id", ""))
	var raw_type: Variant = serialized_payload.get("node_type", NodeType.STANDARD_STEP)
	node.node_type = parse_node_type(str(raw_type)) if raw_type is String else int(raw_type)
	node.narrative_key = str(serialized_payload.get("narrative_key", ""))

	# 解析内联文本（兼容多语言字典与纯字符串格式）
	var raw_inline: Variant = serialized_payload.get("inline_text", "")
	if raw_inline is Dictionary:
		var localized_text_map: Dictionary = raw_inline
		node.inline_text = str(localized_text_map.get("zh_CN", localized_text_map.get("zh-CN", "")))
		if node.inline_text.is_empty() and not localized_text_map.is_empty():
			node.inline_text = str(localized_text_map.values()[0])
	else:
		node.inline_text = str(raw_inline)

	# 深拷贝分支选项、前置依赖与完结变更列表
	node.choices.clear()
	for choice_entry in (serialized_payload.get("choices", []) as Array):
		if choice_entry is Dictionary:
			_append_choice_clone(node, choice_entry as Dictionary)

	node.required_prerequisites.clear()
	for prerequisite_id in (serialized_payload.get("required_prerequisites", []) as Array):
		node.required_prerequisites.append(str(prerequisite_id))
	node.completion_condition_ast = (serialized_payload.get("completion_condition_ast", {}) as Dictionary).duplicate(true)
	node.mutations_on_complete.clear()
	for mutation_entry in (serialized_payload.get("mutations_on_complete", []) as Array):
		if mutation_entry is Dictionary:
			node.mutations_on_complete.append(mutation_entry as Dictionary)
	node.cutscene_trigger = str(serialized_payload.get("cutscene_trigger", "")).strip_edges()
	node.is_optional = bool(serialized_payload.get("is_optional", false))
	return node

## 深拷贝单个分支选项字典并追加到节点选项列表
static func _append_choice_clone(node: NarrativeDAGNode, choice: Dictionary) -> void:
	node.choices.append(choice.duplicate(true))
