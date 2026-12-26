# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/lattice_skill_book/lattice_decompiler_service.gd
# 架构定位: Domain Service / State Orchestrator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/lattice.json | 信号: EventBus 领域广播
# 职责说明: 空间测地线拓扑剪枝降能损、DAG 环路检测与拓扑哈希生成。 剪枝率/能损系数/签名格式由 config/lattice.json 驱动（签名格式 变化会破坏跨版本指纹兼容，
# 改配置需谨慎）。
# 退出语义与设计依据: 业务域第一性原理 / 架构设计规范
# ==============================================================================

## LatticeDecompilerService：Domain Service / State Orchestrator
class_name LatticeDecompilerService extends RefCounted

## 三维点阵空间拉线反编译优化求解器
static func optimize_lattice_path(subgraph_ast: SkillSubgraphAST, learner_intelligence: float) -> Dictionary:
	var path_reduction := GameConfig.get_float("domains.lattice", "decompiler/path_reduction", 0.35) # 空间拓扑测地线缩短 35%
	var loss_coefficient := GameConfig.get_float("domains.lattice", "decompiler/loss_coefficient", 0.40)
	# 归一化分母下限守卫（Inv-VD-1）——配置 0 时 float 除零产出 inf 污染能量损耗指标
	var learner_normalize := maxf(1.0, GameConfig.get_float("domains.lattice", "decompiler/learner_normalize", 50.0))
	var min_sentences := GameConfig.get_int("domains.lattice", "decompiler/min_sentences", 1)

	var original_sentences: int = subgraph_ast.sentence_count
	var optimized_sentences: int = max(min_sentences, int(round(float(original_sentences) * (1.0 - path_reduction))))
	subgraph_ast.sentence_count = optimized_sentences

	var loss_bonus: float = path_reduction * loss_coefficient * (max(1.0, learner_intelligence) / learner_normalize)

	return {
		"original_sentences": original_sentences,
		"optimized_sentences": optimized_sentences,
		"path_reduction_percent": path_reduction * 100.0,
		"energy_loss_reduction": loss_bonus
	}

## 检测技能 DAG 图中是否存在死循环/环路 (拓扑合法性校验)
static func is_acyclic_dag(subgraph_ast: SkillSubgraphAST) -> bool:
	var in_degree: Dictionary = {}
	var adjacency: Dictionary = {}

	# 1. 初始化各节点入度与邻接表，并统计有向边连接关系
	for node_id in subgraph_ast.nodes:
		_register_dag_node_bucket(node_id, in_degree, adjacency)

	for edge in subgraph_ast.edges:
		var from_node_id: Variant = edge.get("from", "")
		var to_node_id: Variant = edge.get("to", "")
		if in_degree.has(to_node_id) and adjacency.has(from_node_id):
			in_degree[to_node_id] += 1
			adjacency[from_node_id].append(to_node_id)

	# 2. 收集零入度起点并执行 Kahn 拓扑排序剥离后继节点
	var queue: Array[String] = []
	for node_id in in_degree:
		if in_degree[node_id] == 0:
			queue.append(node_id)

	var head: int = 0
	var visited_count := 0
	while head < queue.size():
		var current_node_id: String = queue[head]
		head += 1
		visited_count += 1
		_process_topological_neighbors(current_node_id, adjacency, in_degree, queue)

	return visited_count == subgraph_ast.nodes.size()

## 为拓扑校验图节点初始化入度计数与邻接表桶
static func _register_dag_node_bucket(node_id: Variant, in_degree: Dictionary, adjacency: Dictionary) -> void:
	in_degree[node_id] = 0
	adjacency[node_id] = []

## 消耗拓扑排序当前节点的后继入度
static func _process_topological_neighbors(current_node_id: String, adjacency: Dictionary, in_degree: Dictionary, queue: Array[String]) -> void:
	for next_node_id in adjacency.get(current_node_id, []):
		in_degree[next_node_id] -= 1
		if in_degree[next_node_id] == 0:
			queue.append(next_node_id)

## 为技能子图 AST 生成唯一拓扑签名
static func generate_ast_signature(subgraph_ast: SkillSubgraphAST) -> String:
	var prefix := GameConfig.get_string("domains.lattice", "decompiler/signature_prefix", "AST:")
	var title_separator := GameConfig.get_string("domains.lattice", "decompiler/signature_title_sep", ":")
	var node_format := GameConfig.get_string("domains.lattice", "decompiler/signature_node_format", "%s:%s;")

	var sorted_keys: Array = subgraph_ast.nodes.keys()
	sorted_keys.sort()
	var parts := PackedStringArray()
	parts.resize(sorted_keys.size() + 1)
	parts[0] = prefix + subgraph_ast.skill_name + title_separator
	for node_index in range(sorted_keys.size()):
		var node_key: Variant = sorted_keys[node_index]
		var node_entry: Dictionary = subgraph_ast.nodes[node_key]
		parts[node_index + 1] = node_format % [node_key, node_entry.get("symbol", "")]

	subgraph_ast.signature_hash = "".join(parts).sha256_text()
	return subgraph_ast.signature_hash
