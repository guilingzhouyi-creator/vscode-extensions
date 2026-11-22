# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_lifecycle_physiology.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 7 生命体质与生命周期 (Lifecycle & Physiology Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_lifecycle_physiology 测试契约
# ==============================================================================

## TestLifecycleDomain：单元测试：领域 7 生命体质与生命周期 (Lifecycle & Physiology Tests)
class_name TestLifecycleDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results := []
	results.append(test_physiology_sheet_initialization())
	results.append(test_lifespan_iso_equivalence())
	results.append(test_mana_backfire_risk())
	results.append(test_lifecycle_rejuvenation_fsm())

	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return { "domain": "Domain 07: 生命体质与生命周期", "all_passed": all_passed, "results": results }

## 执行测试断言：test_physiology_sheet_initialization
static func test_physiology_sheet_initialization() -> Dictionary:
	var sheet := CharacterPhysiologySheet.new()
	var somatic_factor = LifecycleAndPhysiologySolver.calculate_somatic_function(sheet)
	var passed: Variant = (somatic_factor > 0.0) and (sheet.heart_core_integrity == 1.0)
	return { "test": "TC-LIFE-01: 生理面板与三大生理指标初始化", "passed": passed, "sf": somatic_factor }

## 执行测试断言：test_lifespan_iso_equivalence
static func test_lifespan_iso_equivalence() -> Dictionary:
	var human := CharacterPhysiologySheet.new()
	human.raw_chronological_age = 50.0
	human.lifespan_scale = 1.0 # 50%

	var elf := CharacterPhysiologySheet.new()
	elf.raw_chronological_age = 250.0
	elf.lifespan_scale = 5.0 # 50%

	var local_entry = LifecycleAndPhysiologySolver.calculate_somatic_function(human)
	var somatic_event = LifecycleAndPhysiologySolver.calculate_somatic_function(elf)
	var passed: Variant = abs(local_entry - somatic_event) < 0.01
	return { "test": "TC-LIFE-02: 跨种族0-100岁ISO标准原器等效函数", "passed": passed, "sf_h": local_entry, "sf_e": somatic_event }

## 执行测试断言：test_mana_backfire_risk
static func test_mana_backfire_risk() -> Dictionary:
	var sheet := CharacterPhysiologySheet.new()
	sheet.mana_aptitude = CharacterPhysiologySheet.ManaAptitude.MANA_ADAPTOR # threshold = 1
	var safe_risk = LifecycleAndPhysiologySolver.evaluate_mana_backfire_risk(sheet, 1)
	var high_risk = LifecycleAndPhysiologySolver.evaluate_mana_backfire_risk(sheet, 5)
	var passed: Variant = (safe_risk == 0.0) and (high_risk > 0.5)
	return { "test": "TC-LIFE-03: 越阶施法与魔适者反噬概率断言", "passed": passed, "high_risk": high_risk }

## 执行测试断言：test_lifecycle_rejuvenation_fsm
static func test_lifecycle_rejuvenation_fsm() -> Dictionary:
	var sheet := CharacterPhysiologySheet.new()
	sheet.raw_chronological_age = 70.0
	var age_step = LifecycleEvolutionFSM.age_character_years(sheet, 20.0) # age = 90
	var rejuv_sf = LifecycleEvolutionFSM.apply_rejuvenation(sheet, 30.0) # age = 60
	var passed: Variant = age_step.near_eol and (rejuv_sf > age_step.new_sf)
	return { "test": "TC-LIFE-04: 岁月衰老演化与生机逆龄调和状态机", "passed": passed, "rejuv_sf": rejuv_sf }
