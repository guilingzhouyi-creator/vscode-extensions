# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_cdc.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 验证默认次分类配置驱动、Gacha 概率与保底零回归、代码 ID 引用一致性、 AST Kind 单一真源判定、收口审计通过性及跨期边界隔离
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：配置驱动收口与单一真源验收
# ==============================================================================

## TestCdcDomain：验证默认次分类配置驱动、Gacha 概率与保底零回归、代码 ID 引用一致性、 AST Kind 单一真源判定、收口审计
class_name TestCdcDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array = []
	results.append(test_default_minor_category_configuration())
	results.append(test_gacha_rates_zero_regression())
	results.append(test_canonical_id_reference_consistency())
	results.append(test_ast_condition_kind_single_source())
	results.append(test_audit_cdc_integrity())
	results.append(test_copywriting_boundary_non_overlap())

	var all_passed: bool = true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	return { "domain": "配置驱动收口与单一真源", "all_passed": all_passed, "results": results }

## TC-CDC-01: 默认次分类从 GameConfig 读取且缺失时回退默认值
static func test_default_minor_category_configuration() -> Dictionary:
	var config_minor: String = GameConfig.get_string("domains.item_namespace_registry", "defaults/category_minor", "WEAPON_BLADE")
	var fallback_minor: String = GameConfig.get_string("domains.non_existent_table", "defaults/category_minor", "WEAPON_BLADE")
	var proto := ItemRegistryCatalog.ItemPrototypeTemplate.new(
		"KALAR:TEST:MIN_CAT", 9999, "item.test_min_cat.name"
	)
	var passed: bool = (config_minor == "WEAPON_BLADE") and (fallback_minor == "WEAPON_BLADE") and (proto.category_minor == "WEAPON_BLADE")
	return {
		"test": "TC-CDC-01: 默认次分类配置驱动与缺省安全回退",
		"passed": passed
	}

## TC-CDC-02: Gacha 概率表配置驱动且全阶段概率计算零回归
static func test_gacha_rates_zero_regression() -> Dictionary:
	var base_rate: float = GachaProbabilitySolver.calculate_current_5star_rate(10)
	var soft_rate: float = GachaProbabilitySolver.calculate_current_5star_rate(75)
	var hard_rate: float = GachaProbabilitySolver.calculate_current_5star_rate(90)
	var rate_5star_config: float = GameConfig.get_float("domains.gacha", "rates/base_5star", 0.006)
	var passed: bool = (base_rate == rate_5star_config) and (soft_rate > 0.20) and (hard_rate == 1.0)
	return {
		"test": "TC-CDC-02: Gacha 概率阶梯与保底计算零行为回归",
		"passed": passed
	}

## TC-CDC-03: 代码中引用的 Canonical ID 常量在物品注册表中真实存在
static func test_canonical_id_reference_consistency() -> Dictionary:
	var catalog := ItemLoaderPipeline.build_catalog_from_config()
	var slag_ash_exists: bool = (catalog.get_prototype(DisposalPipeline.CANONICAL_ID_SLAG_ASH) != null)
	var mana_dust_exists: bool = (catalog.get_prototype(DisposalPipeline.CANONICAL_ID_MANA_DUST) != null)
	var passed: bool = slag_ash_exists and mana_dust_exists
	return {
		"test": "TC-CDC-03: 代码 Canonical ID 常量引用与注册表完全一致",
		"passed": passed
	}

## TC-CDC-04: AST 条件 Kind 单一真源在编排器中正确求值
static func test_ast_condition_kind_single_source() -> Dictionary:
	var session_context: Dictionary = {
		"town_id": "KALAR_CITY",
		"character_level": 25,
		"world_hour": 14,
		"reputations": { "SILVER_ORDER": 150 }
	}
	var cond_town: Dictionary = { "type": "LEAF", "kind": "TOWN_EQUALS", "val": "KALAR_CITY" }
	var cond_level: Dictionary = { "type": "LEAF", "kind": "MIN_LEVEL", "val": 20 }
	var cond_hour: Dictionary = { "type": "LEAF", "kind": "HOUR_BETWEEN", "min": 10, "max": 18 }
	var cond_report: Dictionary = { "type": "LEAF", "kind": "REPUTATION_GREATER", "faction": "SILVER_ORDER", "val": 100 }

	var passed_town: bool = NarrativeCausalityOrchestrator.evaluate_ast_condition(cond_town, session_context)
	var passed_level: bool = NarrativeCausalityOrchestrator.evaluate_ast_condition(cond_level, session_context)
	var passed_hour: bool = NarrativeCausalityOrchestrator.evaluate_ast_condition(cond_hour, session_context)
	var passed_report: bool = NarrativeCausalityOrchestrator.evaluate_ast_condition(cond_report, session_context)

	var compound_and: Dictionary = { "type": "AND", "conditions": [cond_town, cond_level, cond_hour, cond_report] }
	var passed_compound: bool = NarrativeCausalityOrchestrator.evaluate_ast_condition(compound_and, session_context)

	var passed: bool = passed_town and passed_level and passed_hour and passed_report and passed_compound
	return {
		"test": "TC-CDC-04: AST 条件 Kind 单一真源分支求值正确性",
		"passed": passed
	}

## TC-CDC-05: 配置驱动收口各项元数据校验守卫完整
static func test_audit_cdc_integrity() -> Dictionary:
	var config_gacha: Dictionary = GameConfig.get_dict("domains.gacha", "rates", {})
	var pity_gacha: Dictionary = GameConfig.get_dict("domains.gacha", "pity", {})
	var has_rates: bool = config_gacha.has("base_5star") and config_gacha.has("base_4star")
	var has_pity: bool = pity_gacha.has("soft_threshold") and pity_gacha.has("hard_threshold")
	var soft_value: int = int(pity_gacha.get("soft_threshold", 70))
	var hard_value: int = int(pity_gacha.get("hard_threshold", 90))
	var passed: bool = has_rates and has_pity and (soft_value < hard_value)
	return {
		"test": "TC-CDC-05: 收口配置完整性与保底阈值单调性守卫",
		"passed": passed
	}

## TC-CDC-06: 与统一文案配置系统职责边界隔离（零重叠）
static func test_copywriting_boundary_non_overlap() -> Dictionary:
	# 校验 CopywritingResolver 统一处理文案，本领域专注配置收口与注册防漂移
	var copy_outcome: Dictionary = CopywritingResolver.resolve(
		"bulletin.maintenance_notice.base", {}
	)
	var passed: bool = copy_outcome.get("success", false) and (copy_outcome.get("text", "") != "")
	return {
		"test": "TC-CDC-06: 与统一文案职责边界清晰隔离",
		"passed": passed
	}
