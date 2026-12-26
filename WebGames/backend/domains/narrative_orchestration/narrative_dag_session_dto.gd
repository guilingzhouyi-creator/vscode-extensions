# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/narrative_orchestration/narrative_dag_session_dto.gd
# 架构定位: Domain FSM / Lifecycle Session Engine
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/narrative_orchestration.json | 信号: EventBus 领域广播
# 职责说明: 序列化并承载 DAG 执行引擎的运行时活跃状态、已完成集合与上下文，支持存盘恢复
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## NarrativeDagSessionDTO：Domain FSM / Lifecycle Session Engine
class_name NarrativeDagSessionDTO
extends RefCounted

var graph_id: String = ""
var active_node_ids: Array[String] = []
var completed_node_ids: Array[String] = []
var runtime_context: Dictionary = {}
var is_terminated: bool = false
var snapshot_timestamp_utc: int = 0

func _init(initial_graph_id: String = "") -> void:
	graph_id = initial_graph_id
	active_node_ids = []
	completed_node_ids = []
	runtime_context = {}
	is_terminated = false
	snapshot_timestamp_utc = 0

## 序列化当前对象为通用字典传输结构
func to_dto() -> Dictionary:
	return {
		"graph_id": graph_id,
		"active_node_ids": active_node_ids.duplicate(),
		"completed_node_ids": completed_node_ids.duplicate(),
		"runtime_context": runtime_context.duplicate(true),
		"is_terminated": is_terminated,
		"snapshot_timestamp_utc": snapshot_timestamp_utc
	}

## 从输入字典反序列化还原传输对象
static func from_dto(serialized_payload: Dictionary) -> RefCounted:
	var session: NarrativeDagSessionDTO = NarrativeDagSessionDTO.new()
	if serialized_payload.is_empty():
		return session
	session.graph_id = str(serialized_payload.get("graph_id", ""))
	session.active_node_ids.assign(serialized_payload.get("active_node_ids", []))
	session.completed_node_ids.assign(serialized_payload.get("completed_node_ids", []))
	session.runtime_context = (serialized_payload.get("runtime_context", {}) as Dictionary).duplicate(true)
	session.is_terminated = bool(serialized_payload.get("is_terminated", false))
	session.snapshot_timestamp_utc = int(serialized_payload.get("snapshot_timestamp_utc", 0))
	return session
