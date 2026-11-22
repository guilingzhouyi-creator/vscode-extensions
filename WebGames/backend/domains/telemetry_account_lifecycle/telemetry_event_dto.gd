# ==============================================================================
# 模块归属: 业务领域层 (Domains · 治理、权限与持久化集群 (Governance & Persistence))
# 文件路径: res://backend/domains/telemetry_account_lifecycle/telemetry_event_dto.gd
# 架构定位: Value Object DTO / Data Transport Model
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/telemetry_account_lifecycle.json | 信号: EventBus 领域广播
# 职责说明: 封装遥测埋点事件 UUID、生命周期阶段、会话时长与自定义多维属性
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## TelemetryEventDTO：Value Object DTO / Data Transport Model
class_name TelemetryEventDTO
extends RefCounted

var event_id: String = ""                        # 事件唯一 UUID
var event_name: String = ""                      # 如 "ACCOUNT_LOGIN_SUCCESS"
var account_id: String = ""                      # 关联账户 ID
var character_id: String = ""                    # 关联角色 ID
var timestamp_utc: int = 0                       # 事件发生时间戳 (UTC)
var session_duration_seconds: float = 0.0        # 本次会话已持续时长
var payload_attributes: Dictionary = {}          # 自定义多维指标 (客户端版本、设备类型等)

## 遥测事件 DTO 构造（ID/名称/账户/时间/时长/多维属性）
func _init(
	initial_event_id: String = "",
	initial_event_name: String = "",
	initial_account_id: String = "",
	initial_timestamp_utc: int = 0,
	initial_duration_seconds: float = 0.0,
	initial_payload: Dictionary = {}
) -> void:
	event_id = initial_event_id
	event_name = initial_event_name
	account_id = initial_account_id
	timestamp_utc = initial_timestamp_utc
	session_duration_seconds = initial_duration_seconds
	payload_attributes = initial_payload
