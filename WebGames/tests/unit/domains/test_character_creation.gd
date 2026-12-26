# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_character_creation.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 15 角色创生与种族资质分配 (Character Creation Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_character_creation 测试契约
# ==============================================================================

## TestCharacterCreationDomain：单元测试：领域 15 角色创生与种族资质分配 (Character Creation Tests)
class_name TestCharacterCreationDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results := []
	results.append(test_dice_and_point_buy())
	results.append(test_trait_karma_balance())
	results.append(test_character_creation_output())
	results.append(test_attribute_conversion_engine())
	# 配置驱动角色创建系统升级与开局事件流接入（专属套件并入本域）
	var opening_pipeline_outcome := TestCharacterCreationAndOpeningPipeline.run_all_tests()
	results.append_array(opening_pipeline_outcome.get("results", []))
	# 文字版角色序章执行内核与占位符引擎（专属套件并入本域）
	var prologue_pipeline_outcome := TestPrologueCoreAndPlaceholderPipeline.run_all_tests()
	results.append_array(prologue_pipeline_outcome.get("results", []))
	# 世界内角色权威创建与时空装配流水线（专属套件并入本域）
	var authoritative_outcome := TestAuthoritativeCharacterCreationPipeline.run_all_tests()
	results.append_array(authoritative_outcome.get("results", []))

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return { "domain": "Domain 15: 角色创生与种族资质分配", "all_passed": all_passed, "results": results }

## 执行测试断言：test_dice_and_point_buy
static func test_dice_and_point_buy() -> Dictionary:
	var roll_value = AttributeInitSolver.roll_4d6_drop_lowest()
	var in_range: Variant = (roll_value >= 3 and roll_value <= 18)
	# 掷骰映射统一等级（1~6）
	var mapped = AttributeInitSolver.map_roll_to_level(roll_value)
	var mapped_passed: Variant = mapped >= AttributeConversionEngine.min_level() and mapped <= AttributeConversionEngine.max_level()

	# 天平购点（统一等级 1~6，每级消耗 = 等级数，池 21）
	var valid_allocation := { "STR": 5, "CON": 4, "INT": 4, "AGI": 3, "SPR": 2, "VIT": 2 } # 20 点
	var outcome_valid = AttributeInitSolver.validate_point_buy_allocation(valid_allocation, 21)

	var invalid_allocation := { "STR": 7, "CON": 4, "INT": 4, "AGI": 3, "SPR": 2, "VIT": 2 } # 7 超出 [1, 6]
	var outcome_invalid = AttributeInitSolver.validate_point_buy_allocation(invalid_allocation, 21)

	var passed: Variant = in_range and mapped_passed and outcome_valid.valid and (not outcome_invalid.valid)
	return { "test": "TC-CREATE-01: 4d6 掷骰映射统一等级与 21 购点等级约束", "passed": passed }

## 执行测试断言：test_trait_karma_balance
static func test_trait_karma_balance() -> Dictionary:
	var selected := ["PRIMORDIAL_RESONANCE", "HEART_CORE_FISSURE"] # +3 -3 = 0
	var check = InnateTraitRegistry.validate_traits_selection(selected, 0)
	var passed: Variant = check.valid and (check.balance == 0)
	return { "test": "TC-CREATE-02: 先天天赋正面特质与负面缺陷因果守恒", "passed": passed }

## 执行测试断言：test_character_creation_output
static func test_character_creation_output() -> Dictionary:
	var call_outcome = CharacterCreationService.create_new_character(
		"艾尔登",
		"IMPERIAL_NOBLE",
		"CENTRAL_CONTINENT",
		{ "STR": 4, "CON": 3, "INT": 4, "AGI": 2, "SPR": 2, "VIT": 2 },
		["PRIMORDIAL_RESONANCE"]
	)
	var sheet: CharacterPhysiologySheet = call_outcome.physiology_sheet
	# 等级域：创角分配原样落位；INT 4 级（人类）→ 实际 = 1000 × 成长(3) × 天赋系数 1.2
	var level_passed: Variant = (sheet.get_level("INT") == 4) and (sheet.race_id == "HUMAN")
	var coefficient_passed = is_equal_approx(float(sheet.base_coefficients.get("INT", 0.0)), 1.2) # 始源共鸣 INT 系数修正
	var actual_passed = sheet.get_actual_value("INT") > 0.0 and sheet.get_actual_value("STR") > 0.0
	var passed: Variant = level_passed and coefficient_passed and actual_passed and (sheet.somatic_function > 0.0) and (call_outcome.wallet.gold == 500)
	return { "test": "TC-CREATE-03: 创角聚合生成统一六维基础属性与种族/天赋系数修正", "passed": passed }

## 执行测试断言：test_attribute_conversion_engine
static func test_attribute_conversion_engine() -> Dictionary:
	# 人类基准十进制与满级原值（6 级 × 每级基准 = 600/60/6000/600/60/6000）
	var base_passed: Variant = is_equal_approx(AttributeConversionEngine.human_base("STR"), 100.0) \
		and is_equal_approx(AttributeConversionEngine.human_base("AGI"), 10.0) \
		and is_equal_approx(AttributeConversionEngine.human_base("INT"), 1000.0) \
		and is_equal_approx(AttributeConversionEngine.human_base("SPR"), 100.0) \
		and is_equal_approx(AttributeConversionEngine.human_base("CON"), 10.0) \
		and is_equal_approx(AttributeConversionEngine.human_base("VIT"), 1000.0) \
		and (AttributeConversionEngine.max_level() == 6)

	var full := CharacterPhysiologySheet.new()
	for entry_key in AttributeConversionEngine.DEFAULT_STAT_LIST:
		full.set_level(entry_key, 6)
		full.set_progress(entry_key, 1.0)
	var full_passed: Variant = is_equal_approx(full.get_actual_value("STR"), 600.0) \
		and is_equal_approx(full.get_actual_value("AGI"), 60.0) \
		and is_equal_approx(full.get_actual_value("INT"), 6000.0) \
		and is_equal_approx(full.get_actual_value("SPR"), 600.0) \
		and is_equal_approx(full.get_actual_value("CON"), 60.0) \
		and is_equal_approx(full.get_actual_value("VIT"), 6000.0)

	# 死区：等级 1 进度 0 → 连续等级量 0 → 实际值 0（STR 参考 0~50 全零）
	var fresh := CharacterPhysiologySheet.new()
	var dead_passed: Variant = is_equal_approx(fresh.get_actual_value("STR"), 0.0)

	# 种族系数数组：HIGH_ELF INT ×1.2（等级相同、底层实际值联动）
	var elf := CharacterPhysiologySheet.new()
	elf.race_id = "HIGH_ELF"
	elf.set_level("INT", 6)
	elf.set_progress("INT", 1.0)
	var race_passed: Variant = is_equal_approx(elf.get_actual_value("INT"), 6000.0 * 1.2)

	# 6 级上限：越级拒绝
	var capacity := CharacterPhysiologySheet.new()
	capacity.set_level("STR", 6)
	var capacity_passed: Variant = (not capacity.set_level("STR", 7)) and (capacity.get_level("STR") == 6) and (not AttributeConversionEngine.validate_level(7))

	# 配置联动：底层系数变化 → 等级不变、实际值随之变化
	var linked := CharacterPhysiologySheet.new()
	linked.set_level("STR", 6)
	linked.set_progress("STR", 1.0)
	var before := linked.get_actual_value("STR")
	linked.base_coefficients["STR"] = 2.0
	var linked_passed: Variant = (linked.get_level("STR") == 6) and is_equal_approx(linked.get_actual_value("STR"), before * 2.0)

	var passed: Variant = base_passed and full_passed and dead_passed and race_passed and capacity_passed and linked_passed
	return { "test": "TC-CREATE-04: 统一换算基准（人类基准/满级原值/死区/种族系数/6级上限/配置联动）", "passed": passed }
