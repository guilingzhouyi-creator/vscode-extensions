# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/event_extractor/composite_event_dto.gd
# 架构定位: Value Object DTO / Data Transport Model
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: item_statistics,
# telemetry_account_lifecycle | 配置: config/domains/event_extractor.json | 信号: EventBus 领域广播
# 职责说明: 组合事件数据契约：一次业务事务（同一 transaction_id）的全部原始事件 折叠为一个 CompositeEventDTO（物品流 + 货币增量 + 元数据）； 提供
# DTO 与分组规则表的 Schema 校验（全配置驱动，规则由 event_extractor.json 提供）。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## CompositeEventDTO：Value Object DTO / Data Transport Model
class_name CompositeEventDTO
extends RefCounted

var event_name: String = ""          # 组合事件名（规则表驱动，如 "transaction.cdkey_redeemed"）
var account_id: String = ""          # 账号 UID（隔离维度，必填）
var transaction_id: String = ""      # 事务相关性键（一次业务动作一个键，组合分组依据）
var item_flows: Array = []           # 物品流：[{ "canonical_id", "event_type", "quantity" }...]
var currency_delta: Dictionary = {}  # 货币增量（可选，如 { "gold": -100, "copper": 5000 }）
var meta: Dictionary = {}            # 事务元数据（来源渠道/原因码/审计锚点）
var timestamp_utc: int = 0

## 追加一条物品流（quantity 必须为正整数）
func add_item_flow(canonical_id: String, event_type: String, quantity: int) -> void:
	if canonical_id.is_empty() or quantity <= 0:
		return
	item_flows.append({ "canonical_id": canonical_id, "event_type": event_type, "quantity": quantity })

## 追加货币增量（delta 可为负）
func add_currency_delta(currency_key: String, delta: int) -> void:
	if delta == 0:
		return
	currency_delta[currency_key] = int(currency_delta.get(currency_key, 0)) + delta

# ==============================================================================
# Schema 校验
# ==============================================================================

## DTO 完整性校验：账号/事务键非空、事件名非空、物品流事件类型合法且数量为正
static func validate_dto(event_record: CompositeEventDTO) -> Dictionary:
	var violations: Array[String] = []
	if event_record.account_id.is_empty():
		violations.append(GameConfig.resolve_i18n_text("protocol.events.account_id_empty"))
	if event_record.transaction_id.is_empty():
		violations.append(GameConfig.resolve_i18n_text("protocol.events.transaction_id_empty"))
	if event_record.event_name.is_empty():
		violations.append(GameConfig.resolve_i18n_text("protocol.events.event_name_empty"))
	for flow in event_record.item_flows:
		_validate_single_item_flow(flow as Dictionary, violations)
	if not violations.is_empty():
		return { "valid": false, "violations": violations }
	return { "valid": true }

## 校验单条物品流载荷标识、事件类型与数量正值约束
static func _validate_single_item_flow(flow_dictionary: Dictionary, violations: Array[String]) -> void:
	if flow_dictionary.is_empty() or flow_dictionary.get("canonical_id", "") == "":
		violations.append(GameConfig.resolve_i18n_text("protocol.events.item_flow_missing_id"))
		return
	if not is_valid_event_type(str(flow_dictionary.get("event_type", ""))):
		violations.append(GameConfig.resolve_i18n_text("protocol.events.item_flow_invalid_type", {"event_type": str(flow_dictionary.get("event_type", ""))}))
	if int(flow_dictionary.get("quantity", 0)) <= 0:
		violations.append(GameConfig.resolve_i18n_text("protocol.events.item_flow_non_positive", {"canonical_id": str(flow_dictionary.get("canonical_id", ""))}))

## 分组规则表条目校验：source_event 合法、group_key 非空、composite_event 非空
static func validate_grouping_rule(rule: Dictionary) -> Dictionary:
	var violations: Array[String] = []
	var source := str(rule.get("source_event", ""))
	if not is_valid_event_type(source):
		violations.append(GameConfig.resolve_i18n_text("protocol.events.source_invalid_type", {"source": source}))
	if str(rule.get("group_key", "")).is_empty():
		violations.append(GameConfig.resolve_i18n_text("protocol.events.group_key_empty"))
	if str(rule.get("composite_event", "")).is_empty():
		violations.append(GameConfig.resolve_i18n_text("protocol.events.composite_event_empty"))
	if not violations.is_empty():
		return { "valid": false, "violations": violations }
	return { "valid": true }

# ==============================================================================
# 内部实现
# ==============================================================================

const VALID_EVENT_TYPES: Array[String] = [
	ItemStatisticsSolver.EVENT_ITEM_GRANTED,
	ItemStatisticsSolver.EVENT_ITEM_CONSUMED,
	ItemStatisticsSolver.EVENT_ITEM_DESTROYED,
	ItemStatisticsSolver.EVENT_ITEM_TRADED,
	ItemStatisticsSolver.EVENT_ITEM_FORGED,
	ItemStatisticsSolver.EVENT_ITEM_CLAWED_BACK
]

## 校验原始物品事件类型是否属于已注册事件集合
static func is_valid_event_type(event_type: String) -> bool:
	if event_type.is_empty():
		return false
	return VALID_EVENT_TYPES.has(event_type)
