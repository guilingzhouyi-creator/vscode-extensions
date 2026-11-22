# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/contract_registry/domain_view_mapping_snapshot.gd
# 架构定位: Value Object DTO / Data Transport Model
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/contract_registry.json | 信号: EventBus 领域广播
# 职责说明: 46 后端域 × 17 前端视图映射的只读快照 DTO，承接审计报告四分类，供 CI 门禁与自检消费
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## DomainViewMappingSnapshot：Value Object DTO / Data Transport Model
class_name DomainViewMappingSnapshot
extends Resource

enum CoverageStatus {
	FULL,           # 完全覆盖
	PARTIAL,        # 部分覆盖
	MISSING,        # 完全缺失
	INFRA           # INFRA 后台服务（豁免）
}

@export var domain_name: String = ""
@export var coverage_status: CoverageStatus = CoverageStatus.MISSING
@export var backend_file_count: int = 0
@export var backend_static_method_count: int = 0
@export var frontend_view_names: Array[String] = []
@export var frontend_tab_names: Array[String] = []
@export var contract_ids: Array[String] = []  # 关联的契约条目 ID 列表


## 序列化快照为字典（覆盖状态枚举转字符串 + 三数组副本）
func to_dto() -> Dictionary:
	# 1. 将 CoverageStatus 枚举转换为大写状态字符串
	var status_label := "MISSING"
	match coverage_status:
		CoverageStatus.FULL: status_label = "FULL"
		CoverageStatus.PARTIAL: status_label = "PARTIAL"
		CoverageStatus.MISSING: status_label = "MISSING"
		CoverageStatus.INFRA: status_label = "INFRA"

	# 2. 复制视图名、页签名与契约 ID 数组，防止外部直接修改快照内部切片
	var views_copy: Array[String] = []
	for view_name in frontend_view_names:
		views_copy.append(view_name)

	var tabs_copy: Array[String] = []
	for tab_name in frontend_tab_names:
		tabs_copy.append(tab_name)

	var ids_copy: Array[String] = []
	for contract_id in contract_ids:
		ids_copy.append(contract_id)

	return {
		"domain_name": domain_name,
		"coverage_status": status_label,
		"backend_file_count": backend_file_count,
		"backend_static_method_count": backend_static_method_count,
		"frontend_view_names": views_copy,
		"frontend_tab_names": tabs_copy,
		"contract_ids": ids_copy
	}


## 从字典重建快照（coverage_status 恒取 String 单形态；非 String 一律触发 DtoShapeViolation 审计拒绝）
static func from_dto(snapshot_dictionary: Dictionary) -> Resource:
	var snapshot := new()
	if snapshot_dictionary == null or snapshot_dictionary.is_empty():
		return snapshot

	# 1. 解析覆盖状态字符串（非 String 形态触发 DtoShapeViolation 日志并置 MISSING）
	snapshot.domain_name = String(snapshot_dictionary.get("domain_name", ""))
	var raw_status: Variant = snapshot_dictionary.get("coverage_status", "MISSING")
	if raw_status is String:
		match String(raw_status).to_upper():
			"FULL": snapshot.coverage_status = CoverageStatus.FULL
			"PARTIAL": snapshot.coverage_status = CoverageStatus.PARTIAL
			"MISSING": snapshot.coverage_status = CoverageStatus.MISSING
			"INFRA": snapshot.coverage_status = CoverageStatus.INFRA
			_: snapshot.coverage_status = CoverageStatus.MISSING
	else:
		EventBusCore.get_instance().emit_log("warn", TemplateFormatter.format("DtoShapeViolation: coverage_status is not String ({type}), rejected as MISSING", {"type": str(raw_status)}))
		snapshot.coverage_status = CoverageStatus.MISSING

	# 2. 恢复数量统计与视图名/页签名/契约 ID 强类型数组
	snapshot.backend_file_count = int(snapshot_dictionary.get("backend_file_count", 0))
	snapshot.backend_static_method_count = int(snapshot_dictionary.get("backend_static_method_count", 0))

	var raw_views: Variant = snapshot_dictionary.get("frontend_view_names", [])
	if raw_views is Array:
		var parsed_views: Array[String] = []
		for raw_view_name in raw_views:
			parsed_views.append(String(raw_view_name))
		snapshot.frontend_view_names = parsed_views
	else:
		snapshot.frontend_view_names = []

	var raw_tabs: Variant = snapshot_dictionary.get("frontend_tab_names", [])
	if raw_tabs is Array:
		var parsed_tabs: Array[String] = []
		for raw_tab_name in raw_tabs:
			parsed_tabs.append(String(raw_tab_name))
		snapshot.frontend_tab_names = parsed_tabs
	else:
		snapshot.frontend_tab_names = []

	var raw_contracts: Variant = snapshot_dictionary.get("contract_ids", [])
	if raw_contracts is Array:
		var parsed_contracts: Array[String] = []
		for raw_contract_id in raw_contracts:
			parsed_contracts.append(String(raw_contract_id))
		snapshot.contract_ids = parsed_contracts
	else:
		snapshot.contract_ids = []

	return snapshot
