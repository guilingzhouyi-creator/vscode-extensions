# ==============================================================================
# 模块归属: 业务领域层 (Domains · 角色创建集群 (Character Creation))
# 文件路径: res://backend/domains/character_creation/mod_manifest_rule_helper.gd
# 架构定位: Domain Validation Helper / Starter Kit, Reference & DAG Rules
# 依赖与触发: 上游: ModManifestValidator
#   下游: DestinyModManifestDTO, GameConfig, PrologueDagRegistry, CausalityDagValidator
# 职责说明: 承载命途 MOD 清单的结构化诊断条目封装、界面能力模式校验、初始套件校验、跨表引用校验与序章 DAG 图元校验。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔无头领域隔离契约 (Inv-DESTINY-PRECHECK-1)
# ==============================================================================

## ModManifestRuleHelper：命途 MOD 清单规则与引用校验助手
class_name ModManifestRuleHelper
extends RefCounted

const VALID_UI_MODES: Array[String] = ["INHERIT", "ALLOW_MANUAL", "FORCE_RANDOM"]
const STARTER_KIT_MAX_ITEMS: int = 10

## 向结构化诊断收集列表追加标准错因条目
static func append_diagnostic(
	diagnostic_entries: Array[Dictionary],
	code: String,
	message: String,
	field_path: String = "",
	entity_identifier: String = "",
	fix_suggestion: String = ""
) -> void:
	diagnostic_entries.append({
		"error_code": code,
		"code": code,
		"message": message,
		"field_path": field_path,
		"entity_id": entity_identifier,
		"fix_suggestion": fix_suggestion
	})


## 按 i18n 键装配结构化诊断条目并追加至列表（避免循环体内散落多路 Config 查询）
static func append_i18n_diagnostic(
	diagnostic_entries: Array[Dictionary],
	code: String,
	message_key: String,
	message_parameters: Dictionary,
	field_path: String,
	entity_identifier: String,
	fix_key: String,
	fix_parameters: Dictionary = {}
) -> void:
	var resolved_message: String = GameConfig.resolve_i18n_text(message_key, message_parameters)
	var resolved_fix: String = GameConfig.resolve_i18n_text(fix_key, fix_parameters)
	append_diagnostic(diagnostic_entries, code, resolved_message, field_path, entity_identifier, resolved_fix)

## 校验界面身世与特质选择模式声明
static func validate_ui_capabilities(ui_capabilities: Dictionary, diagnostic_entries: Array[Dictionary]) -> void:
	if ui_capabilities.has("origin_selection_mode"):
		var origin_mode: String = str(ui_capabilities.get("origin_selection_mode", "")).strip_edges()
		if not origin_mode.is_empty() and not VALID_UI_MODES.has(origin_mode):
			append_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_INVALID_UI_MODE,
				GameConfig.resolve_i18n_text("mod_validation.invalid_ui_mode", {"field_name": "origin_selection_mode", "mode": origin_mode}),
				"destinies.ui_capabilities.origin_selection_mode",
				origin_mode,
				GameConfig.resolve_i18n_text("mod_validation.invalid_ui_mode.fix")
			)

	if ui_capabilities.has("trait_selection_mode"):
		var trait_mode: String = str(ui_capabilities.get("trait_selection_mode", "")).strip_edges()
		if not trait_mode.is_empty() and not VALID_UI_MODES.has(trait_mode):
			append_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_INVALID_UI_MODE,
				GameConfig.resolve_i18n_text("mod_validation.invalid_ui_mode", {"field_name": "trait_selection_mode", "mode": trait_mode}),
				"destinies.ui_capabilities.trait_selection_mode",
				trait_mode,
				GameConfig.resolve_i18n_text("mod_validation.invalid_ui_mode.fix")
			)

## 校验自定义初始行囊套件集合及件数上限
static func validate_custom_starter_kits(
	custom_kits: Dictionary,
	diagnostic_entries: Array[Dictionary],
	enforce_addon_caps: bool = true
) -> void:
	for kit_identifier in custom_kits.keys():
		_validate_single_starter_kit(str(kit_identifier), custom_kits[kit_identifier], diagnostic_entries, enforce_addon_caps)

## 校验单个自定义初始行囊套件结构与件数上限
static func _validate_single_starter_kit(
	kit_identifier: String,
	raw_kit: Variant,
	diagnostic_entries: Array[Dictionary],
	enforce_addon_caps: bool = true
) -> void:
	# 1. 校验套件标识及字典结构合法性
	var kit_field_path: String = "destinies.custom_starter_kits." + kit_identifier
	if kit_identifier.strip_edges().is_empty() or not (raw_kit is Dictionary):
		append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_KIT_INVALID,
			GameConfig.resolve_i18n_text("mod_validation.kit_invalid_struct", {"kit_id": kit_identifier}),
			kit_field_path,
			kit_identifier,
			GameConfig.resolve_i18n_text("mod_validation.kit_invalid_struct.fix")
		)
		return

	var kit_map: Dictionary = raw_kit
	var items_value: Variant = kit_map.get("initial_items", [])
	if not (items_value is Array):
		append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_KIT_INVALID,
			GameConfig.resolve_i18n_text("mod_validation.kit_items_not_array", {"kit_id": kit_identifier}),
			kit_field_path + ".initial_items",
			kit_identifier,
			GameConfig.resolve_i18n_text("mod_validation.kit_items_not_array.fix")
		)
		return

	# 2. 逐项校验物品条目并累计总件数
	var items_array: Array = items_value
	var total_count: int = 0
	for item_entry in items_array:
		var step_count: int = _validate_and_count_kit_item(item_entry)
		if step_count <= 0:
			append_i18n_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_KIT_INVALID,
				"mod_validation.kit_item_invalid",
				{"kit_id": kit_identifier},
				kit_field_path + ".initial_items",
				kit_identifier,
				"mod_validation.kit_item_invalid.fix"
			)
			return
		total_count += step_count

	# 3. 附加包模式下强制校验总件数上限
	if enforce_addon_caps and total_count > STARTER_KIT_MAX_ITEMS:
		append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_KIT_INVALID,
			GameConfig.resolve_i18n_text("mod_validation.kit_count_exceeded", {"max_items": STARTER_KIT_MAX_ITEMS, "kit_id": kit_identifier}),
			kit_field_path + ".initial_items",
			kit_identifier,
			GameConfig.resolve_i18n_text("mod_validation.kit_count_exceeded.fix", {"max_items": STARTER_KIT_MAX_ITEMS})
		)

## 校验并统计单个初始套件物品条目的数量
static func _validate_and_count_kit_item(item_entry: Variant) -> int:
	if not (item_entry is Dictionary):
		return -1
	var item_entry_map: Dictionary = item_entry
	var canonical_identifier: String = str(item_entry_map.get("canonical_id", "")).strip_edges()
	var count: int = int(item_entry_map.get("count", 1))
	if canonical_identifier.is_empty() or count <= 0:
		return -1
	return count

## 校验身世条目声明的初始套件与序章 DAG 引用有效性（联合配置与基础包引用上下文）
static func validate_origin_references(
	manifest_model: DestinyModManifestDTO,
	diagnostic_entries: Array[Dictionary],
	base_manifest: Variant = null
) -> void:
	# 1. 聚合基础配置与基础引用包中的可用套件及 DAG 键集
	var combined_kits: Dictionary = GameConfig.get_dict(GameConfigTables.DOMAINS_STARTER_LOADOUT, "starter_kits", {}).duplicate()
	var combined_dags: Dictionary = GameConfig.get_dict(GameConfigTables.NARRATIVES_PROLOGUE_DAG_CATALOG, "dag_graphs", {}).duplicate()
	if base_manifest is Dictionary:
		var base_map: Dictionary = base_manifest as Dictionary
		var extra_kits: Variant = base_map.get("custom_starter_kits", {})
		if extra_kits is Dictionary:
			combined_kits.merge(extra_kits as Dictionary, true)
		var extra_dags: Variant = base_map.get("dag_graphs", {})
		if extra_dags is Dictionary:
			combined_dags.merge(extra_dags as Dictionary, true)
	elif base_manifest is DestinyModManifestDTO:
		var base_dto := base_manifest as DestinyModManifestDTO
		combined_kits.merge(base_dto.custom_starter_kits, true)
		combined_dags.merge(base_dto.dag_graphs, true)

	# 2. 逐条校验自定义身世声明的套件与序章 DAG 引用
	var origin_index: int = 0
	for origin_entry in manifest_model.custom_origins:
		var origin_identifier: String = str(origin_entry.get("origin_id", "")).strip_edges()
		var kit_identifier: String = str(origin_entry.get("starter_kit_id", "")).strip_edges()
		if not kit_identifier.is_empty() and not manifest_model.custom_starter_kits.has(kit_identifier) and not combined_kits.has(kit_identifier):
			append_i18n_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_UNKNOWN_KIT_REF,
				"mod_validation.unknown_kit_ref",
				{"kit_id": kit_identifier},
				"destinies.custom_origins[" + str(origin_index) + "].starter_kit_id",
				origin_identifier,
				"mod_validation.unknown_kit_ref.fix"
			)
		var dag_identifier: String = str(origin_entry.get("prologue_dag_id", "")).strip_edges()
		var has_declared_dags: bool = not manifest_model.dag_graphs.is_empty() or not combined_dags.is_empty()
		if has_declared_dags and not dag_identifier.is_empty() and not manifest_model.dag_graphs.has(dag_identifier) and not combined_dags.has(dag_identifier):
			append_i18n_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_UNKNOWN_DAG_REF,
				"mod_validation.unknown_dag_ref",
				{"dag_id": dag_identifier},
				"destinies.custom_origins[" + str(origin_index) + "].prologue_dag_id",
				origin_identifier,
				"mod_validation.unknown_dag_ref.fix"
			)
		origin_index += 1

## 校验清单附带的全部序章 DAG 图元拓扑合法性
static func validate_dag_graphs(dag_graphs: Dictionary, diagnostic_entries: Array[Dictionary]) -> void:
	for graph_identifier_variant in dag_graphs.keys():
		var graph_identifier: String = str(graph_identifier_variant)
		var raw_graph: Variant = dag_graphs[graph_identifier_variant]
		# 1. 校验单个 DAG 图元原始字典结构
		if not (raw_graph is Dictionary):
			append_i18n_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_INVALID_DAG_GRAPH,
				"mod_validation.invalid_dag_struct",
				{"graph_id": graph_identifier},
				"dag_graphs." + graph_identifier,
				graph_identifier,
				"mod_validation.invalid_dag_struct.fix"
			)
			continue
		# 2. 装配图元模型并校验因果拓扑合法性
		var graph_model := PrologueDagRegistry.assemble_graph_from_raw(graph_identifier, raw_graph as Dictionary)
		var validation_result := CausalityDagValidator.validate_graph(graph_model)
		if not bool(validation_result.get("is_valid", false)):
			append_i18n_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_INVALID_DAG_GRAPH,
				"mod_validation.dag_validation_failed",
				{"graph_id": graph_identifier},
				"dag_graphs." + graph_identifier,
				graph_identifier,
				"mod_validation.dag_validation_failed.fix"
			)
