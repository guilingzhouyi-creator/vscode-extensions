# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/contract_registry/contract_registry_entry.gd
# 架构定位: Domain Registry / Specification Catalog
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/contract_registry.json | 信号: EventBus 领域广播
# 职责说明: 单一契约端点条目，承载 46 后端域 ↔ 17 前端视图之间的单一事实来源映射定义
# 退出语义与设计依据: 业务域第一性原理 / 单一事实源契约条目规范
# ==============================================================================

## ContractRegistryEntry：Domain Registry / Specification Catalog
class_name ContractRegistryEntry
extends Resource

enum EndpointKind {
	DTO, # Domain DTO -> View ViewModel 转换契约
	EVENT, # Domain Event -> View Signal 订阅契约
	COMMAND, # View Command -> Domain Service 调用契约
	GM_READONLY # INFRA 域 GM 只读契约入口
}

# ---- 契约标识 ----
@export var contract_id: String = "" # 唯一 ID，格式：CT-{DOMAIN}-{VIEW}-{SEQ}
@export var contract_version: int = 1 # Inv-CT-3 整数递增版本号

# ---- 域 ↔ 视图 ↔ 端点三元坐标 ----
@export var domain_name: String = "" # 后端域标识
@export var view_name: String = "" # 前端视图标识
@export var endpoint_kind: EndpointKind = EndpointKind.DTO

# ---- 契约字段映射（DTO/Event 契约用）----
@export var source_path: String = "" # 后端来源路径
@export var target_path: String = "" # 前端目标路径
@export var field_mapping: Array = [] # [{backend_field, view_field, transform_kind, transform_config}]
@export var transform_kind: String = "identity" # identity/cast/format/enum_map/aggregate/filter

# ---- 事件契约专属字段（Event 契约用）----
@export var event_name: String = "" # EventBus 事件名
@export var signal_name: String = "" # 前端 View 信号名
@export var event_filter: Dictionary = {} # 事件过滤器（domain/actor/resource 前置匹配）

# ---- 命令契约专属字段（Command 契约用）----
@export var service_path: String = "" # 后端 Service 全限定名
@export var method_name: String = "" # 后端方法名
@export var params_schema: Array = [] # 参数 schema
@export var response_dto: String = "" # 响应 DTO 类型名

# ---- 契约生命周期与审计 ----
@export var breaking_change_note: String = "" # 破坏性变更说明（Inv-CT-3）
@export var coverage_marker: String = "" # 显式覆盖标记 ""/MISSING（Inv-CT-7，替代字符串魔法判定）
@export var infra_exempt: bool = false # INFRA 域豁免标记（Inv-CT-6）
@export var deprecated: bool = false
@export var replacement_contract_id: String = ""
@export var created_at: String = ""
@export var last_reviewed_at: String = ""


## 对偶序列化：转换为字典 DTO
func to_dto() -> Dictionary:
	# 1. 将端点枚举转换为字符串标签
	var kind_label: String = "DTO"
	match endpoint_kind:
		EndpointKind.DTO: kind_label = "DTO"
		EndpointKind.EVENT: kind_label = "EVENT"
		EndpointKind.COMMAND: kind_label = "COMMAND"
		EndpointKind.GM_READONLY: kind_label = "GM_READONLY"

	# 2. 过滤并拷贝字段映射与参数 schema 字典数组
	var clean_field_mapping: Array[Dictionary] = []
	for mapping_item in field_mapping:
		if mapping_item is Dictionary:
			clean_field_mapping.append(mapping_item)

	var clean_parameter_schema: Array[Dictionary] = []
	for schema_item in params_schema:
		if schema_item is Dictionary:
			clean_parameter_schema.append(schema_item)

	return {
		"contract_id": contract_id,
		"contract_version": contract_version,
		"domain_name": domain_name,
		"view_name": view_name,
		"endpoint_kind": kind_label,
		"source_path": source_path,
		"target_path": target_path,
		"field_mapping": clean_field_mapping,
		"transform_kind": transform_kind,
		"event_name": event_name,
		"signal_name": signal_name,
		"event_filter": event_filter.duplicate(true),
		"service_path": service_path,
		"method_name": method_name,
		"params_schema": clean_parameter_schema,
		"response_dto": response_dto,
		"breaking_change_note": breaking_change_note,
		"coverage_marker": coverage_marker,
		"infra_exempt": infra_exempt,
		"deprecated": deprecated,
		"replacement_contract_id": replacement_contract_id,
		"created_at": created_at,
		"last_reviewed_at": last_reviewed_at
	}


## 解析整数或字符串形式的端点类型到 EndpointKind 枚举（默认 DTO）
static func _parse_endpoint_kind(kind_value: Variant) -> EndpointKind:
	if kind_value is int:
		return kind_value as EndpointKind
	if kind_value is String:
		match String(kind_value).to_upper():
			"DTO": return EndpointKind.DTO
			"EVENT": return EndpointKind.EVENT
			"COMMAND": return EndpointKind.COMMAND
			"GM_READONLY": return EndpointKind.GM_READONLY
	return EndpointKind.DTO


## 提取并过滤字典数组元素，忽略非 Dictionary 项
static func _clone_dict_array(raw_list: Variant) -> Array[Dictionary]:
	var parsed: Array[Dictionary] = []
	if not (raw_list is Array):
		return parsed
	for raw_entry in raw_list:
		if raw_entry is Dictionary:
			parsed.append(raw_entry as Dictionary)
	return parsed


## 对偶反序列化：从字典 DTO 构建条目（Inv-CT-4 容错降级与字段守卫）
static func from_dto(source_dictionary: Dictionary) -> Resource:
	var entry: ContractRegistryEntry = new()
	if source_dictionary == null or source_dictionary.is_empty():
		return entry

	# 1. 恢复契约坐标与字段映射定义
	entry.contract_id = String(source_dictionary.get("contract_id", ""))
	entry.contract_version = int(source_dictionary.get("contract_version", 1))
	entry.domain_name = String(source_dictionary.get("domain_name", ""))
	entry.view_name = String(source_dictionary.get("view_name", ""))
	entry.endpoint_kind = _parse_endpoint_kind(source_dictionary.get("endpoint_kind", "DTO"))
	entry.source_path = String(source_dictionary.get("source_path", ""))
	entry.target_path = String(source_dictionary.get("target_path", ""))
	entry.field_mapping = _clone_dict_array(source_dictionary.get("field_mapping", []))
	entry.transform_kind = String(source_dictionary.get("transform_kind", "identity"))
	entry.event_name = String(source_dictionary.get("event_name", ""))
	entry.signal_name = String(source_dictionary.get("signal_name", ""))

	# 2. 恢复事件过滤器、命令参数 schema 与生命周期元数据
	var raw_event_filter: Variant = source_dictionary.get("event_filter", {})
	entry.event_filter = (raw_event_filter as Dictionary).duplicate(true) if raw_event_filter is Dictionary else {}

	entry.service_path = String(source_dictionary.get("service_path", ""))
	entry.method_name = String(source_dictionary.get("method_name", ""))
	entry.params_schema = _clone_dict_array(source_dictionary.get("params_schema", []))
	entry.response_dto = String(source_dictionary.get("response_dto", ""))
	entry.breaking_change_note = String(source_dictionary.get("breaking_change_note", ""))
	entry.coverage_marker = String(source_dictionary.get("coverage_marker", ""))
	entry.infra_exempt = bool(source_dictionary.get("infra_exempt", false))
	entry.deprecated = bool(source_dictionary.get("deprecated", false))
	entry.replacement_contract_id = String(source_dictionary.get("replacement_contract_id", ""))
	entry.created_at = String(source_dictionary.get("created_at", ""))
	entry.last_reviewed_at = String(source_dictionary.get("last_reviewed_at", ""))

	return entry
