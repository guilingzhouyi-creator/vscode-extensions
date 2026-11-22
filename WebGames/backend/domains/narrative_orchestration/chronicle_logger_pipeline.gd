# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/narrative_orchestration/chronicle_logger_pipeline.gd
# 架构定位: Business Pipeline / Transaction Safe Orchestrator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/narrative_orchestration.json | 信号: EventBus 领域广播
# 职责说明: 记录重大因果大事件、生成确定性事件指纹哈希并构建不可逆世界编年史
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## ChronicleLoggerPipeline：Business Pipeline / Transaction Safe Orchestrator
class_name ChronicleLoggerPipeline
extends RefCounted

## ChronicleEntryDTO：编年史条目数据传输模型
class ChronicleEntryDTO extends RefCounted:
	var entry_hash: String
	var event_id: String
	var event_title: String
	var timestamp_utc: int
	var causal_summary: String

	## 编年史条目构造（哈希/事件/时间/因果摘要）
	func _init(
		initial_entry_hash: String,
		initial_event_id: String,
		initial_event_title: String,
		initial_timestamp_utc: int,
		initial_causal_summary: String
	) -> void:
		entry_hash = initial_entry_hash
		event_id = initial_event_id
		event_title = initial_event_title
		timestamp_utc = initial_timestamp_utc
		causal_summary = initial_causal_summary

## 记录重大因果事件：确定性指纹哈希（SHA-256 前 16 位大写）入不可逆编年史
static func log_chronicle_event(
	chronicle_history: Array[ChronicleEntryDTO],
	event: NarrativeEventAggregate,
	timestamp_utc: int,
	summary: String
) -> ChronicleEntryDTO:
	var raw_fingerprint := "%s:%s:%d:%s" % [event.event_id, event.event_title, timestamp_utc, summary]
	var event_hash: String = raw_fingerprint.sha256_text().substr(0, 16).to_upper()

	var entry := ChronicleEntryDTO.new(event_hash, event.event_id, event.event_title, timestamp_utc, summary)
	chronicle_history.append(entry)
	return entry
