# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_backend_i18n_error_placeholder_closure.gd
# 架构定位: Backend Constantification, i18n & Placeholder Verification Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/contracts/, backend/infrastructure/ | 下游:
# tests/reports/
# 职责说明: 验证全域错误码目录与常量双向对齐、配置表常量可达性、叙事与多语言零旧占位符以及 MOD Tier3 运行时多语言覆盖与热切换恢复能力。
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 多语言契约、占位符命名与 MOD 扩展验证规范
# ==============================================================================

## TestBackendI18nErrorPlaceholderClosure：后端常量、文本库与占位符契约单元测试套件
class_name TestBackendI18nErrorPlaceholderClosure
extends RefCounted

const ERRORS_CATALOG_DISK_PATH: String = "res://config/infrastructure/errors_catalog.json"
const I18N_EN_DISK_PATH: String = "res://config/i18n/en_US.json"
const I18N_ZH_DISK_PATH: String = "res://config/i18n/zh_CN.json"

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var test_outcomes: Array[Dictionary] = []
	test_outcomes.append(test_error_catalog_and_bilingual_resolution())
	test_outcomes.append(test_i18n_key_parity_and_placeholder_hygiene())
	test_outcomes.append(test_game_config_tables_resolution())
	test_outcomes.append(test_mod_i18n_tier3_override_and_locale_switch())

	var passed_total: int = 0
	for outcome in test_outcomes:
		if bool(outcome.get("passed", false)):
			passed_total += 1

	return {
		"domain": "后端常量化、多语言与占位符契约",
		"passed_count": passed_total,
		"total_count": test_outcomes.size(),
		"all_passed": passed_total == test_outcomes.size(),
		"results": test_outcomes
	}

static func _make_outcome(label: String, violations: Array[String]) -> Dictionary:
	return {
		"test": label,
		"passed": violations.is_empty(),
		"detail": "; ".join(violations.slice(0, 6)),
		"violations": violations
	}

static func _read_json_dict(resource_path: String) -> Dictionary:
	var handle := FileAccess.open(resource_path, FileAccess.READ)
	if handle == null:
		return {}
	var text := handle.get_as_text()
	handle.close()
	var parsed: Variant = JSON.parse_string(text)
	return parsed if parsed is Dictionary else {}

static func _verify_catalog_entries_bilingual_templates(catalog_errors: Dictionary, violations: Array[String]) -> void:
	for code_key_variant in catalog_errors.keys():
		var code_key := str(code_key_variant)
		var entry := ErrorCodeRegistry.lookup(code_key)
		if entry == null:
			violations.append("Catalog code not registered in ErrorCodeRegistry: %s" % code_key)
			continue
		var normalized_key := entry.message_key.replace("/", ".")
		for locale_name in ["zh_CN", "en_US"]:
			var template_text := GameConfig.lookup_i18n_template(normalized_key, locale_name)
			if template_text.is_empty():
				violations.append("Missing i18n template (%s) for code=%s key=%s" % [locale_name, code_key, normalized_key])
			elif TemplateFormatter.has_legacy_percent_placeholders(template_text):
				violations.append("Legacy percent placeholder found (%s) for key=%s" % [locale_name, normalized_key])

## TC-I18N-01: 全域错误码目录、BackendErrorCodes 常量与双语解析一致性断言
static func test_error_catalog_and_bilingual_resolution() -> Dictionary:
	var violations: Array[String] = []
	var saved_locale: String = GameConfig.get_runtime_locale()
	var catalog_doc := _read_json_dict(ERRORS_CATALOG_DISK_PATH)
	var catalog_errors: Dictionary = catalog_doc.get("errors", {}) if catalog_doc.get("errors") is Dictionary else {}
	if catalog_errors.size() < 250:
		violations.append("errors_catalog.json entries count unexpectedly low: %d" % catalog_errors.size())

	var sample_codes: Array[String] = [
		BackendErrorCodes.ERR_UNAUTHORIZED,
		BackendErrorCodes.ERR_INVALID_PARAMETER,
		BackendErrorCodes.GATEWAY_ERR_WORLD_UNBOUND,
		BackendErrorCodes.ERR_CHARACTER_CREATE_FAILED,
		BackendErrorCodes.ERR_DESTINY_INVALID_DAG_GRAPH,
		BackendErrorCodes.ERR_SERVER_MAINTENANCE,
		BackendErrorCodes.ERR_INVALID_MOD_MANIFEST
	]
	for constant_code in sample_codes:
		if not catalog_errors.has(constant_code) or ErrorCodeRegistry.lookup(constant_code) == null:
			violations.append("Sample BackendErrorCodes registration missing: %s" % constant_code)

	_verify_catalog_entries_bilingual_templates(catalog_errors, violations)

	GameConfig.set_runtime_locale("zh_CN")
	var envelope_zh := UnifiedProtocolFactory.create_error_from_code(
		"req_i18n_01",
		BackendErrorCodes.ERR_INVALID_PARAMETER,
		{"param": "schema_check"}
	)
	if envelope_zh.message_key != "errors.invalid_parameter":
		violations.append("Envelope message_key mismatch: %s" % envelope_zh.message_key)
	if str(envelope_zh.message_parameters.get("param", "")) != "schema_check":
		violations.append("Envelope message_parameters lost param parameter")
	if envelope_zh.error_message.is_empty():
		violations.append("Envelope zh_CN error_message is empty")

	GameConfig.set_runtime_locale("en_US")
	var envelope_en := UnifiedProtocolFactory.create_error_from_code(
		"req_i18n_02",
		BackendErrorCodes.ERR_INVALID_PARAMETER,
		{"param": "schema_check"}
	)
	if envelope_en.error_message.is_empty():
		violations.append("Envelope en_US error_message is empty")
	if envelope_en.error_message == envelope_zh.error_message:
		violations.append("en_US and zh_CN rendered identical error_message for ERR_INVALID_PARAMETER")

	GameConfig.set_runtime_locale(saved_locale)
	return _make_outcome("TC-I18N-01: 全域错误码目录、常量与双语结构化信封解析一致", violations)

## TC-I18N-02: en_US 与 zh_CN 词典键对等与旧式占位符清零断言
static func test_i18n_key_parity_and_placeholder_hygiene() -> Dictionary:
	var violations: Array[String] = []
	var english_mapping := _read_json_dict(I18N_EN_DISK_PATH)
	var chinese_mapping := _read_json_dict(I18N_ZH_DISK_PATH)
	if english_mapping.size() < 2500 or chinese_mapping.size() < 2500:
		violations.append("i18n dictionary size below expectation: en=%d zh=%d" % [english_mapping.size(), chinese_mapping.size()])
	if english_mapping.size() != chinese_mapping.size():
		violations.append("i18n dictionary count mismatch: en=%d zh=%d" % [english_mapping.size(), chinese_mapping.size()])
	for entry_key in english_mapping.keys():
		if not chinese_mapping.has(entry_key):
			violations.append("Key missing in zh_CN.json: %s" % str(entry_key))
			break
		var english_text := str(english_mapping[entry_key])
		var chinese_text := str(chinese_mapping[entry_key])
		if TemplateFormatter.has_legacy_percent_placeholders(english_text):
			violations.append("Legacy placeholder in en_US.json key: %s" % str(entry_key))
			break
		if TemplateFormatter.has_legacy_percent_placeholders(chinese_text):
			violations.append("Legacy placeholder in zh_CN.json key: %s" % str(entry_key))
			break
	return _make_outcome("TC-I18N-02: en_US 与 zh_CN 词典全键对等及零旧占位符断言", violations)

## TC-I18N-03: GameConfigTables 表名常量与已装载配置表可达性断言
static func test_game_config_tables_resolution() -> Dictionary:
	var violations: Array[String] = []
	var required_tables: Array[String] = [
		GameConfigTables.INFRASTRUCTURE_ERRORS_CATALOG,
		GameConfigTables.DOMAINS_ACCOUNT,
		GameConfigTables.DOMAINS_WORLD_GATEWAY,
		GameConfigTables.DOMAINS_WORLD_STATE,
		GameConfigTables.DOMAINS_CHARACTER_CREATION,
		GameConfigTables.NARRATIVES_ERRORS,
		GameConfigTables.NARRATIVES_WORKSHOP,
		GameConfigTables.I18N_EN_US,
		GameConfigTables.I18N_ZH_CN
	]
	for table_name in required_tables:
		if not GameConfig.has_table(table_name):
			violations.append("GameConfig missing table declared in GameConfigTables: %s" % table_name)
	return _make_outcome("TC-I18N-03: GameConfigTables 核心常量表名可达性断言", violations)

## TC-I18N-04: MOD Tier3 多语言运行期覆写、渲染缓存隔离与卸载还原完整性断言
static func test_mod_i18n_tier3_override_and_locale_switch() -> Dictionary:
	var violations: Array[String] = []
	var saved_locale: String = GameConfig.get_runtime_locale()
	var saved_mod_i18n: Dictionary = GameConfig.get_mod_i18n_dictionaries()
	var initial_version: int = GameConfig.get_mod_i18n_version()

	GameConfig.set_runtime_locale("zh_CN")
	var baseline_narrative := EventBusCore.render_narrative("combat/parry_interrupt", ["Alice", "Parry", "Bob", "Slash"])
	if baseline_narrative.is_empty() or baseline_narrative.contains("{"):
		violations.append("Baseline narrative failed to render cleanly: %s" % baseline_narrative)

	GameConfig.set_mod_i18n_dictionaries({
		"zh_CN": {
			"errors.unauthorized": "ModAuthBlock:{domain}",
			"narratives.combat.parry_interrupt": "[MOD]{actor}|{defender_verb}|{target}|{attacker_verb}"
		},
		"en_US": {
			"errors.unauthorized": "ModAuthBlockEn:{domain}",
			"narratives.combat.parry_interrupt": "[MOD-EN]{actor}|{defender_verb}|{target}|{attacker_verb}"
		}
	})
	if GameConfig.get_mod_i18n_version() <= initial_version:
		violations.append("GameConfig.get_mod_i18n_version() did not advance after set_mod_i18n_dictionaries")

	var override_envelope_zh := UnifiedProtocolFactory.create_error_from_code(
		"req_mod_01", BackendErrorCodes.ERR_UNAUTHORIZED, {"domain": "gateway"}
	)
	if override_envelope_zh.error_message != "ModAuthBlock:gateway":
		violations.append("MOD zh_CN override not applied to error envelope: %s" % override_envelope_zh.error_message)

	var override_narrative_zh := EventBusCore.render_narrative("combat/parry_interrupt", ["Alice", "Parry", "Bob", "Slash"])
	if override_narrative_zh != "[MOD]Alice|Parry|Bob|Slash":
		violations.append("MOD zh_CN override not applied to EventBusCore.render_narrative: %s" % override_narrative_zh)

	GameConfig.set_runtime_locale("en_US")
	var override_envelope_en := UnifiedProtocolFactory.create_error_from_code(
		"req_mod_02", BackendErrorCodes.ERR_UNAUTHORIZED, {"domain": "gateway"}
	)
	if override_envelope_en.error_message != "ModAuthBlockEn:gateway":
		violations.append("MOD en_US locale switch not applied: %s" % override_envelope_en.error_message)

	var override_narrative_en := EventBusCore.render_narrative("combat/parry_interrupt", ["Alice", "Parry", "Bob", "Slash"])
	if override_narrative_en != "[MOD-EN]Alice|Parry|Bob|Slash":
		violations.append("MOD en_US override not applied to EventBusCore.render_narrative: %s" % override_narrative_en)

	GameConfig.set_runtime_locale("zh_CN")
	if saved_mod_i18n.is_empty():
		GameConfig.clear_mod_i18n_dictionaries()
	else:
		GameConfig.set_mod_i18n_dictionaries(saved_mod_i18n)
	var restored_narrative := EventBusCore.render_narrative("combat/parry_interrupt", ["Alice", "Parry", "Bob", "Slash"])
	if restored_narrative != baseline_narrative:
		violations.append("Baseline narrative not restored after clear_mod_i18n_dictionaries: got=%s expected=%s" % [restored_narrative, baseline_narrative])

	GameConfig.set_runtime_locale(saved_locale)
	return _make_outcome("TC-I18N-04: MOD Tier3 多语言覆写与卸载还原完整断言", violations)
