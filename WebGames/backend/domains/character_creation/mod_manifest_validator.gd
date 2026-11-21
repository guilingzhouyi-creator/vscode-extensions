# ==============================================================================
# 模块归属: 业务领域层 (Domains · 角色创建集群 (Character Creation))
# 文件路径: res://backend/domains/character_creation/mod_manifest_validator.gd
# 架构定位: Domain Logic Component / Single-Pack Manifest Validator
# 依赖与触发: 上游: ModPrecheckAndAdaptationSolver | 下游: DestinyModManifestDTO, GameConfig
#   配置: config/domains/character_creation/core.json | 信号: 无
# 职责说明: 负责单包命途 MOD 清单的数据合规性校验、身世数值预算审查、因果天平代数和判定与初始行囊上限守卫。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔无头领域隔离契约 (Inv-DESTINY-PRECHECK-1)
# ==============================================================================

## ModManifestValidator：单包命途 MOD 清单静态合规性校验器
class_name ModManifestValidator
extends RefCounted

const VALID_ATTRIBUTE_KEYS: Array[String] = ["STR", "AGI", "CON", "INT", "SPR", "VIT"]
const VALID_TRAIT_TYPES: Array[String] = ["POSITIVE", "NEGATIVE"]
const ATTR_BONUS_MIN: int = -2
const ATTR_BONUS_MAX: int = 3
const ATTR_NET_SUM_MIN: int = -2
const ATTR_NET_SUM_MAX: int = 4
const INITIAL_GOLD_MIN: int = 0
const INITIAL_GOLD_MAX: int = 1000
const CAUSALITY_NET_TOLERANCE: int = 1

## 校验单个命途 MOD 声明清单的预算边界、因果平衡与初始套件合法性
static func precheck_single_mod(manifest_input: Variant, base_manifest: Variant = null) -> Dictionary:
	# 1. 强转为清单模型并校验 pack_id 非空
	var manifest_model: DestinyModManifestDTO = _coerce_to_manifest_dto(manifest_input)
	var diagnostic_entries: Array[Dictionary] = []
	var enforce_addon_caps: bool = not (manifest_model.pack_profile in ["OFFICIAL_BASE", "TOTAL_CONVERSION"])

	if manifest_model.pack_id.strip_edges().is_empty():
		ModManifestRuleHelper.append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_EMPTY_PACK_ID,
			GameConfig.resolve_i18n_text("mod_validation.empty_pack_id"),
			"pack.json.pack_id",
			"",
			GameConfig.resolve_i18n_text("mod_validation.empty_pack_id.fix")
		)

	# 2. 分项校验 UI 模式、身世、特质、配对预设、初始套件与 DAG 图元
	ModManifestRuleHelper.validate_ui_capabilities(manifest_model.ui_capabilities, diagnostic_entries)
	_validate_custom_origins(manifest_model.custom_origins, diagnostic_entries, enforce_addon_caps)
	ModManifestRuleHelper.validate_origin_references(manifest_model, diagnostic_entries, base_manifest)
	_validate_custom_traits(manifest_model.custom_traits, diagnostic_entries)
	_validate_paired_presets(manifest_model.paired_presets, manifest_model.custom_traits, diagnostic_entries, base_manifest)
	ModManifestRuleHelper.validate_custom_starter_kits(manifest_model.custom_starter_kits, diagnostic_entries, enforce_addon_caps)
	ModManifestRuleHelper.validate_dag_graphs(manifest_model.dag_graphs, diagnostic_entries)

	# 3. 汇总诊断错误码并返回静态预检结果
	var first_code: String = ""
	var error_code_list: Array = []
	if not diagnostic_entries.is_empty():
		first_code = str(diagnostic_entries[0].get("error_code", ""))
		for diagnostic_entry in diagnostic_entries:
			var error_code: String = str(diagnostic_entry.get("error_code", ""))
			if not error_code.is_empty() and not error_code_list.has(error_code):
				error_code_list.append(error_code)

	var is_valid: bool = diagnostic_entries.is_empty()
	return {
		"valid": is_valid,
		"is_compliant": is_valid,
		"pack_id": manifest_model.pack_id,
		"pack_name": manifest_model.pack_name,
		"error_code": first_code,
		"errors": error_code_list,
		"error_details": diagnostic_entries,
		"diagnostics": diagnostic_entries,
		"manifest": manifest_model
	}

## 将任意清单输入规范化转换为 DestinyModManifestDTO 实例
static func _coerce_to_manifest_dto(manifest_input: Variant) -> DestinyModManifestDTO:
	if manifest_input is DestinyModManifestDTO:
		return manifest_input as DestinyModManifestDTO
	if manifest_input is Dictionary:
		return DestinyModManifestDTO.from_dto(manifest_input as Dictionary)
	return DestinyModManifestDTO.new()

## 校验自定义身世列表中的重复 ID 与逐条预算合法性
static func _validate_custom_origins(
	custom_origins: Array[Dictionary],
	diagnostic_entries: Array[Dictionary],
	enforce_addon_caps: bool = true
) -> void:
	var seen_origin_identifiers: Dictionary = {}
	var origin_index: int = 0
	for origin_entry in custom_origins:
		var origin_identifier: String = str(origin_entry.get("origin_id", "")).strip_edges()
		if not origin_identifier.is_empty():
			if seen_origin_identifiers.has(origin_identifier):
				ModManifestRuleHelper.append_diagnostic(
					diagnostic_entries,
					BackendErrorCodes.ERR_DESTINY_DUPLICATE_ORIGIN_ID,
					GameConfig.resolve_i18n_text("mod_validation.duplicate_origin_id", {"origin_id": origin_identifier}),
					"destinies.custom_origins[" + str(origin_index) + "].origin_id",
					origin_identifier,
					GameConfig.resolve_i18n_text("mod_validation.duplicate_origin_id.fix")
				)
			else:
				seen_origin_identifiers[origin_identifier] = true
		_validate_single_origin_entry(origin_entry, origin_index, diagnostic_entries, enforce_addon_caps)
		origin_index += 1

## 校验单条自定义身世的属性加成预算、总和界限与初始金币上限
static func _validate_single_origin_entry(
	origin_entry: Dictionary,
	origin_index: int,
	diagnostic_entries: Array[Dictionary],
	enforce_addon_caps: bool = true
) -> void:
	var origin_identifier: String = str(origin_entry.get("origin_id", "")).strip_edges()
	var bonus: Variant = origin_entry.get("attribute_bonus", {})
	var net_sum: int = 0
	var is_stat_exceeded: bool = false

	# 1. 校验属性键合法性与单维加成边界
	if bonus is Dictionary:
		var bonus_map: Dictionary = bonus
		for attribute_key_variant in bonus_map.keys():
			var attribute_key: String = str(attribute_key_variant).strip_edges()
			if not VALID_ATTRIBUTE_KEYS.has(attribute_key):
				ModManifestRuleHelper.append_diagnostic(
					diagnostic_entries,
					BackendErrorCodes.ERR_DESTINY_UNKNOWN_ATTRIBUTE_KEY,
					GameConfig.resolve_i18n_text("mod_validation.unknown_attribute_key", {"stat_key": attribute_key, "origin_id": origin_identifier}),
					"destinies.custom_origins[" + str(origin_index) + "].attribute_bonus." + attribute_key,
					origin_identifier,
					GameConfig.resolve_i18n_text("mod_validation.unknown_attribute_key.fix")
				)
				continue
			var bonus_value: int = int(bonus_map[attribute_key_variant])
			if enforce_addon_caps and (bonus_value < ATTR_BONUS_MIN or bonus_value > ATTR_BONUS_MAX):
				is_stat_exceeded = true
			net_sum += bonus_value

	# 2. 校验属性净加成总和与初始金币上限
	if enforce_addon_caps and (is_stat_exceeded or net_sum < ATTR_NET_SUM_MIN or net_sum > ATTR_NET_SUM_MAX):
		ModManifestRuleHelper.append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_STAT_BUDGET_EXCEEDED,
			GameConfig.resolve_i18n_text("mod_validation.stat_budget_exceeded", {"origin_id": origin_identifier}),
			"destinies.custom_origins[" + str(origin_index) + "].attribute_bonus",
			origin_identifier,
			GameConfig.resolve_i18n_text("mod_validation.stat_budget_exceeded.fix")
		)

	var gold: int = int(origin_entry.get("initial_gold", 0))
	if gold < INITIAL_GOLD_MIN or (enforce_addon_caps and gold > INITIAL_GOLD_MAX):
		ModManifestRuleHelper.append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_GOLD_CAP_EXCEEDED,
			GameConfig.resolve_i18n_text("mod_validation.gold_cap_exceeded", {"origin_id": origin_identifier}),
			"destinies.custom_origins[" + str(origin_index) + "].initial_gold",
			origin_identifier,
			GameConfig.resolve_i18n_text("mod_validation.gold_cap_exceeded.fix")
		)

## 校验自定义特质字典结构及正负面极性与因果点数一致性
static func _validate_custom_traits(custom_traits: Dictionary, diagnostic_entries: Array[Dictionary]) -> void:
	for trait_key_variant in custom_traits.keys():
		var trait_identifier: String = str(trait_key_variant).strip_edges()
		var raw_trait: Variant = custom_traits[trait_key_variant]
		# 1. 校验特质键与字典结构有效性
		if trait_identifier.is_empty() or not (raw_trait is Dictionary):
			ModManifestRuleHelper.append_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_CAUSALITY_IMBALANCE,
				GameConfig.resolve_i18n_text("mod_validation.invalid_trait_struct", {"trait_id": trait_identifier}),
				"destinies.custom_traits." + trait_identifier,
				trait_identifier,
				GameConfig.resolve_i18n_text("mod_validation.invalid_trait_struct.fix")
			)
			continue
		# 2. 校验正负面特质类型与因果点数符号一致
		var trait_map: Dictionary = raw_trait
		var raw_type: String = str(trait_map.get("type", "")).strip_edges().to_upper()
		var trait_cost: int = int(trait_map.get("cost", 0))
		var is_polarity_valid: bool = (
			VALID_TRAIT_TYPES.has(raw_type)
			and ((raw_type == "POSITIVE" and trait_cost > 0) or (raw_type == "NEGATIVE" and trait_cost < 0))
		)
		if not is_polarity_valid:
			ModManifestRuleHelper.append_diagnostic(
				diagnostic_entries,
				BackendErrorCodes.ERR_DESTINY_CAUSALITY_IMBALANCE,
				GameConfig.resolve_i18n_text("mod_validation.trait_polarity_mismatch", {"trait_id": trait_identifier}),
				"destinies.custom_traits." + trait_identifier,
				trait_identifier,
				GameConfig.resolve_i18n_text("mod_validation.trait_polarity_mismatch.fix")
			)

## 联合基础与当前特质表校验全部配对预设条目
static func _validate_paired_presets(
	paired_presets: Array[Dictionary],
	custom_traits: Dictionary,
	diagnostic_entries: Array[Dictionary],
	base_manifest: Variant = null
) -> void:
	var combined_traits: Dictionary = GameConfig.get_dict(GameConfigTables.DOMAINS_CHARACTER_CREATION, "traits", {}).duplicate(true)
	if base_manifest is Dictionary:
		var base_traits: Variant = (base_manifest as Dictionary).get("traits", (base_manifest as Dictionary).get("custom_traits", {}))
		if base_traits is Dictionary:
			combined_traits.merge((base_traits as Dictionary), true)
	elif base_manifest is DestinyModManifestDTO:
		combined_traits.merge((base_manifest as DestinyModManifestDTO).custom_traits, true)
	for trait_identifier in custom_traits.keys():
		combined_traits[str(trait_identifier)] = custom_traits[trait_identifier]

	var preset_index: int = 0
	for preset in paired_presets:
		_validate_single_preset_pair(preset, preset_index, combined_traits, diagnostic_entries)
		preset_index += 1

## 校验单组正负特质配对预设的存在性、极性与因果净和容差
static func _validate_single_preset_pair(
	preset: Dictionary,
	preset_index: int,
	combined_traits: Dictionary,
	diagnostic_entries: Array[Dictionary]
) -> void:
	# 1. 校验配对双方标识非空且存在于联合特质表
	var positive_identifier: String = str(preset.get("positive", "")).strip_edges()
	var negative_identifier: String = str(preset.get("negative", "")).strip_edges()
	var preset_field_path: String = "destinies.paired_presets[" + str(preset_index) + "]"
	var paired_entity_identifier: String = positive_identifier + "/" + negative_identifier
	if positive_identifier.is_empty() or negative_identifier.is_empty():
		ModManifestRuleHelper.append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_CAUSALITY_IMBALANCE,
			GameConfig.resolve_i18n_text("mod_validation.paired_preset_empty_id"),
			preset_field_path,
			"",
			GameConfig.resolve_i18n_text("mod_validation.paired_preset_empty_id.fix")
		)
		return
	if not combined_traits.has(positive_identifier) or not combined_traits.has(negative_identifier):
		ModManifestRuleHelper.append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_CAUSALITY_IMBALANCE,
			GameConfig.resolve_i18n_text("mod_validation.paired_preset_undefined_trait"),
			preset_field_path,
			paired_entity_identifier,
			GameConfig.resolve_i18n_text("mod_validation.paired_preset_undefined_trait.fix")
		)
		return

	# 2. 校验正负极性配比与因果点数净和容差
	var positive_config: Dictionary = combined_traits.get(positive_identifier, {})
	var negative_config: Dictionary = combined_traits.get(negative_identifier, {})
	var positive_type: String = str(positive_config.get("type", "")).strip_edges().to_upper()
	var negative_type: String = str(negative_config.get("type", "")).strip_edges().to_upper()
	var positive_cost: int = int(positive_config.get("cost", 0))
	var negative_cost: int = int(negative_config.get("cost", 0))

	var is_type_valid: bool = (positive_type == "POSITIVE" and positive_cost > 0 and negative_type == "NEGATIVE" and negative_cost < 0)
	var is_balance_valid: bool = absi(positive_cost + negative_cost) <= CAUSALITY_NET_TOLERANCE
	if not is_type_valid or not is_balance_valid:
		ModManifestRuleHelper.append_diagnostic(
			diagnostic_entries,
			BackendErrorCodes.ERR_DESTINY_CAUSALITY_IMBALANCE,
			GameConfig.resolve_i18n_text("mod_validation.paired_preset_imbalance", {
				"positive_id": positive_identifier,
				"negative_id": negative_identifier
			}),
			preset_field_path,
			paired_entity_identifier,
			GameConfig.resolve_i18n_text("mod_validation.paired_preset_imbalance.fix")
		)
