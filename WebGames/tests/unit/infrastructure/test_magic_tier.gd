# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_magic_tier.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 魔法双维度体系单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_magic_tier 测试契约
# ==============================================================================

## TestMagicTierDomain：卡拉尔世界引擎 (Kalar World Engine) - 魔法双维度体系单元测试
class_name TestMagicTierDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "魔法双维度体系（阶位梯度 × 能力分级）"

	results.append(_test_rank_gradient_pure())
	results.append(_test_ability_tier_independent())
	results.append(_test_weak_mapping_non_1to1())
	results.append(_test_tier_break_allowed())
	results.append(_test_reference_label())
	results.append(_test_consumer_zero_regression())
	results.append(_test_band_enum_independent())
	results.append(_test_band_deterministic())
	results.append(_test_band_out_of_range())
	results.append(_test_band_name_key())
	results.append(_test_band_consumer_integration())
	results.append(_test_three_dimensions_zero_regression())
	# 运行时门禁验收（TC-M3——装配/数量/索引/字段分离/非法值显式错误）
	results.append(_test_registry_assembled_ready())
	results.append(_test_rank_to_level_invalid_explicit())
	results.append(_test_index_consistency())
	results.append(_test_band_index_consistency())
	results.append(_test_candidates_field_separated())
	results.append(_test_assembly_idempotent())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

## TC-MD-01: 阶位纯梯度（MagicRank RANK_1~11 连续、无能力分级前缀；rank_to_level 严格递增）
static func _test_rank_gradient_pure() -> Dictionary:
	var ranks_passed: bool = MagicTierSnapshot.MagicRank.size() == 11 \
		and MagicTierSnapshot.MagicRank.RANK_1 == 1 \
		and MagicTierSnapshot.MagicRank.RANK_11 == 11
	var monotonic_passed: bool = MagicTierSnapshot.rank_to_level(MagicTierSnapshot.MagicRank.RANK_1) == 1 \
		and MagicTierSnapshot.rank_to_level(MagicTierSnapshot.MagicRank.RANK_4) == 4 \
		and MagicTierSnapshot.rank_to_level(MagicTierSnapshot.MagicRank.RANK_7) == 7 \
		and MagicTierSnapshot.rank_to_level(MagicTierSnapshot.MagicRank.RANK_10) == 10 \
		and MagicTierSnapshot.rank_to_level(MagicTierSnapshot.MagicRank.RANK_11) == 11
	var gradient_config: Dictionary = GameConfig.get_dict("domains.magic_tiers", "rank_gradient", {})
	var keys_pure := true
	var config_levels: Array[int] = []
	for key in gradient_config:
		if not str(key).begins_with("rank_") or _contains_cjk(str(key)):
			keys_pure = false
		config_levels.append(int(gradient_config[key].get("level", 0)))
	config_levels.sort()
	var consecutive := true
	for slot_index in range(config_levels.size()):
		if config_levels[slot_index] != slot_index + 1:
			consecutive = false
			break
	var passed: Variant = ranks_passed and monotonic_passed and keys_pure and consecutive and gradient_config.size() == 11
	return {
		"test": "TC-MD-01: 阶位纯梯度（RANK_1~11 连续无能力前缀 + rank_to_level 严格递增）",
		"passed": passed
	}

## TC-MD-02: 能力分级独立（AbilityTier 四等+超位独立定义，不嵌入阶位名）
static func _test_ability_tier_independent() -> Dictionary:
	var tiers_passed: bool = MagicTierSnapshot.AbilityTier.size() == 5 \
		and MagicTierSnapshot.AbilityTier.ESP == 1 \
		and MagicTierSnapshot.AbilityTier.SUPERTIER == 5
	var tiers_config: Dictionary = GameConfig.get_dict("domains.magic_tiers", "ability_tiers", {})
	var has_five := tiers_config.size() == 5
	var interval_passed := true
	for key in tiers_config:
		var entry: Dictionary = tiers_config[key]
		var interval: Array = entry.get("reference_interval", [])
		if interval.size() != 2:
			interval_passed = false
			break
		var local_entry: int = int(interval[0])
		var next_hi: int = int(interval[1])
		if local_entry < 1 or next_hi > 11 or local_entry > next_hi:
			interval_passed = false
	var passed: Variant = tiers_passed and has_five and interval_passed
	return {
		"test": "TC-MD-02: 能力分级独立（异能/英雄/神圣/真神+超位独立定义，区间自洽可重叠）",
		"passed": passed
	}

## 测试用 MagicTierRegistry 装配（registry 必填后统一经此装配）
static func _make_tier_registry() -> MagicTierRegistry:
	var registry := MagicTierRegistry.new()
	registry.reload_configuration()
	return registry

## TC-MD-03: 弱映射非 1:1（区间查询命中候选集合；3 阶重叠；无逐阶固定映射表）
static func _test_weak_mapping_non_1to1() -> Dictionary:
	var registry := _make_tier_registry()
	var cand_3: Array = MagicAbilityTierResolver.infer_tier_candidates(3, registry)
	var cand_5: Array = MagicAbilityTierResolver.infer_tier_candidates(5, registry)
	var overlap_passed: bool = cand_3 == [1, 2]          # 3 阶 ∈ 异能∩英雄（重叠样例）
	var heroic_passed: bool = cand_5 == [2]              # 5 阶 → 通常概括为英雄级
	var out_of_range: Array = MagicAbilityTierResolver.infer_tier_candidates(99, registry)
	var passed: Variant = overlap_passed and heroic_passed and out_of_range.is_empty()
	return {
		"test": "TC-MD-03: 弱映射非 1:1（区间查询：3 阶→[异能,英雄] 重叠；5 阶→[英雄]）",
		"passed": passed
	}

## TC-MD-04: 越级容忍（SUPERTIER allow_break；其余能力分级默认不突破）
static func _test_tier_break_allowed() -> Dictionary:
	var super_break: bool = MagicAbilityTierResolver.is_tier_break_allowed(5, "")
	var god_no_break: bool = not MagicAbilityTierResolver.is_tier_break_allowed(4, "")
	var passed: Variant = super_break and god_no_break
	return {
		"test": "TC-MD-04: 越级容忍（超位 allow_break=true；真神默认不突破，系统不强制）",
		"passed": passed
	}

## TC-MD-05: 参考标签（经验性称呼键本体，仅展示不作判定）
static func _test_reference_label() -> Dictionary:
	var label: String = MagicAbilityTierResolver.tier_reference_label(2)
	var passed: Variant = label == "magic.ability_tier.heroic_ref"
	return {
		"test": "TC-MD-05: 参考标签（英雄级参考标签键本体，展示用非判定）",
		"passed": passed
	}

static func _make_ready_registry_and_resolve() -> Dictionary:
	var registry := MagicTierRegistry.new()
	registry.reload_configuration()
	var resolver := MagicBaselineResolver.new(registry)
	var action_outcome := resolver.resolve(
		MagicTierSnapshot.MagicForm.INCANTATION,
		MagicTierSnapshot.MagicRank.RANK_5,
		MagicTierSnapshot.ManaAptitude.WORD_SPEAKER,
		MagicTierSnapshot.ProfessionRank.SENIOR_MAGE)
	return {"registry": registry, "resolver": resolver, "result": action_outcome}

## TC-MD-06: 消费方零回归（registry 双体系不变量就绪 + baseline 解析 + 默认强度系数 + mana_gate）
static func _test_consumer_zero_regression() -> Dictionary:
	var bundle := _make_ready_registry_and_resolve()
	var registry: MagicTierRegistry = bundle["registry"]
	var resolver: MagicBaselineResolver = bundle["resolver"]
	var action_outcome: Dictionary = bundle["result"]
	var ready_passed: bool = registry.is_ready()
	var tier_bl: Dictionary = registry.get_tier_baseline(2)
	var tier_passed: bool = tier_bl.get("name_key", "") == "magic.ability_tier.heroic"
	var resolve_passed: bool = action_outcome.get("success", false) and bool(action_outcome.get("magic_domain", false))
	var fallback: float = resolver.get_strength_weight(99)
	var fallback_passed: bool = is_equal_approx(fallback, 1.0)
	var gate_passed: bool = registry.is_mana_gate_passed(MagicTierSnapshot.ManaAptitude.MANA_ADAPTOR)
	var passed: Variant = ready_passed and tier_passed and resolve_passed and fallback_passed and gate_passed
	return {
		"test": "TC-MD-06: 消费方零回归（双体系不变量就绪/基线解析/默认强度系数 1.0/mana_gate 保持）",
		"passed": passed
	}

## TC-RB-01: 档次枚举独立（MagicRankBand LOW/MID/HIGH/SUPERTIER 独立定义，不嵌入阶位名）
static func _test_band_enum_independent() -> Dictionary:
	var bands_passed: bool = MagicTierSnapshot.MagicRankBand.size() == 4 \
		and MagicTierSnapshot.MagicRankBand.LOW == 1 \
		and MagicTierSnapshot.MagicRankBand.SUPERTIER == 4
	var passed: Variant = bands_passed
	return {
		"test": "TC-RB-01: 档次枚举独立（LOW/MID/HIGH/SUPERTIER，不嵌入阶位名）",
		"passed": passed
	}

## TC-RB-02: 确定性判定（rank_to_band 区间分段：每阶恰属一档）
static func _test_band_deterministic() -> Dictionary:
	var registry := _make_tier_registry()
	var passed: Variant = MagicRankBandResolver.rank_to_band(1, registry) == MagicTierSnapshot.MagicRankBand.LOW \
		and MagicRankBandResolver.rank_to_band(3, registry) == MagicTierSnapshot.MagicRankBand.LOW \
		and MagicRankBandResolver.rank_to_band(4, registry) == MagicTierSnapshot.MagicRankBand.MID \
		and MagicRankBandResolver.rank_to_band(6, registry) == MagicTierSnapshot.MagicRankBand.MID \
		and MagicRankBandResolver.rank_to_band(7, registry) == MagicTierSnapshot.MagicRankBand.HIGH \
		and MagicRankBandResolver.rank_to_band(9, registry) == MagicTierSnapshot.MagicRankBand.HIGH \
		and MagicRankBandResolver.rank_to_band(10, registry) == MagicTierSnapshot.MagicRankBand.SUPERTIER \
		and MagicRankBandResolver.rank_to_band(11, registry) == MagicTierSnapshot.MagicRankBand.SUPERTIER
	return {
		"test": "TC-RB-02: 确定性判定（1/3→低阶、4/6→中阶、7/9→高阶、10/11→超位）",
		"passed": passed
	}

## TC-RB-03: 越界拦截（未登记阶位返回 0，不抛 Fatal）
static func _test_band_out_of_range() -> Dictionary:
	var registry := _make_tier_registry()
	var passed: Variant = MagicRankBandResolver.rank_to_band(0, registry) == 0 \
		and MagicRankBandResolver.rank_to_band(12, registry) == 0 \
		and MagicRankBandResolver.rank_to_band(99, registry) == 0
	return {
		"test": "TC-RB-03: 越界拦截（0/12/99 → 0，UNREGISTERED_BAND 语义）",
		"passed": passed
	}

## TC-RB-04: 名键查询（magic.rank_band.*，展示用非判定）
static func _test_band_name_key() -> Dictionary:
	var key: String = MagicRankBandResolver.band_name_key(MagicTierSnapshot.MagicRankBand.MID)
	var passed: Variant = key == "magic.rank_band.mid"
	return {
		"test": "TC-RB-04: 名键查询（中阶 → magic.rank_band.mid）",
		"passed": passed
	}

## TC-RB-05: 消费方接入（registry 档次互斥全覆盖不变量就绪 + get_band_baseline + resolve rank_band）
static func _test_band_consumer_integration() -> Dictionary:
	var bundle := _make_ready_registry_and_resolve()
	var registry: MagicTierRegistry = bundle["registry"]
	var action_outcome: Dictionary = bundle["result"]
	var ready_passed: bool = registry.is_ready()
	var band_bl: Dictionary = registry.get_band_baseline(2)
	var band_passed: bool = band_bl.get("name_key", "") == "magic.rank_band.mid"
	var resolve_passed: bool = int(action_outcome.get("rank_band", -1)) == MagicTierSnapshot.MagicRankBand.MID
	var passed: Variant = ready_passed and band_passed and resolve_passed
	return {
		"test": "TC-RB-05: 消费方接入（互斥全覆盖不变量就绪/get_band_baseline/resolve 含 rank_band）",
		"passed": passed
	}

## TC-RB-06: 三维度零回归（档次为纯增量维度，不参与强度权重；双维度行为保持）
static func _test_three_dimensions_zero_regression() -> Dictionary:
	var registry := MagicTierRegistry.new()
	registry.reload_configuration()
	var resolver := MagicBaselineResolver.new(registry)
	var fifth_outcome := resolver.resolve(
		MagicTierSnapshot.MagicForm.INCANTATION,
		MagicTierSnapshot.MagicRank.RANK_5,
		MagicTierSnapshot.ManaAptitude.WORD_SPEAKER,
		MagicTierSnapshot.ProfessionRank.SENIOR_MAGE)
	var strength_passed: bool = is_equal_approx(float(fifth_outcome.get("strength_weight", 0.0)), 2.4)
	var tier_candidates: Array = fifth_outcome.get("ability_tier", [])
	var tier_passed: bool = tier_candidates == [2]   # 5 阶 → 英雄级（弱映射保持）
	var band_passed: bool = int(fifth_outcome.get("rank_band", -1)) == MagicTierSnapshot.MagicRankBand.MID
	var passed: Variant = fifth_outcome.get("success", false) and strength_passed and tier_passed and band_passed
	return {
		"test": "TC-RB-06: 三维度零回归（强度 2.4 保持/弱映射英雄级保持/档次中阶并存）",
		"passed": passed
	}

## 中文（CJK）检测辅助：含 \u4e00-\u9fff 区间即判定含中文
static func _contains_cjk(text: String) -> bool:
	for slot_index in text.length():
		var code: int = text.unicode_at(slot_index)
		if code >= 0x4E00 and code <= 0x9FFF:
			return true
	return false

## TC-M3-01: 装配就绪（GameBootstrap 唯一装配——六类数量/区间校验通过 is_ready）
static func _test_registry_assembled_ready() -> Dictionary:
	var registry := GameBootstrap.magic_registry()
	var passed: Variant = registry != null and registry.is_ready()
	return { "test": "TC-M3-01: 装配期 registry 就绪（六类数量/区间校验通过）", "passed": passed }

## TC-M3-02: rank_to_level 非法值显式错误（0 哨兵——不静默伪装一阶）
static func _test_rank_to_level_invalid_explicit() -> Dictionary:
	@warning_ignore("int_as_enum_without_match", "int_as_enum_without_cast")
	var invalid: int = MagicTierSnapshot.rank_to_level(99)
	var valid: int = MagicTierSnapshot.rank_to_level(MagicTierSnapshot.MagicRank.RANK_7)
	var passed: Variant = invalid == 0 and valid == 7
	return { "test": "TC-M3-02: rank_to_level 非法值显式错误（0 哨兵，合法 7 保持）", "passed": passed }

## TC-M3-03: rank 反查索引与弱映射解析一致性（装配期索引）
static func _test_index_consistency() -> Dictionary:
	var registry := _make_tier_registry()
	var entry_index: Array = registry.query_tier_candidates(5)
	var old: Array = MagicAbilityTierResolver.infer_tier_candidates(5, registry)
	var passed: Variant = entry_index == old and entry_index == [2]
	return { "test": "TC-M3-03: 索引查询与弱映射解析一致（5 阶→[2] 英雄级）", "passed": passed }

## TC-M3-04: 档次索引确定性（装配期反查——2→LOW/5→MID）
static func _test_band_index_consistency() -> Dictionary:
	var registry := MagicTierRegistry.new()
	registry.reload_configuration()
	var local_entry: int = registry.query_band(2)
	var next_b5: int = registry.query_band(5)
	var passed: Variant = local_entry == MagicTierSnapshot.MagicRankBand.LOW and next_b5 == MagicTierSnapshot.MagicRankBand.MID
	return { "test": "TC-M3-04: 档次索引确定性（2→LOW / 5→MID）", "passed": passed }

## TC-M3-05: ability_tier 标量与候选集合字段分离（禁止隐式类型转换）
static func _test_candidates_field_separated() -> Dictionary:
	var snapshot_bundle := MagicTierSnapshot.new()
	snapshot_bundle.ability_tier = MagicTierSnapshot.AbilityTier.HEROIC
	snapshot_bundle.ability_tier_candidates = [1, 2]
	var passed: Variant = snapshot_bundle.ability_tier == MagicTierSnapshot.AbilityTier.HEROIC \
		and snapshot_bundle.ability_tier_candidates == [1, 2]
	return { "test": "TC-M3-05: ability_tier 标量与候选集合字段分离", "passed": passed }

## TC-M3-06: 装配幂等（registry 唯一——重复装配零开销）
static func _test_assembly_idempotent() -> Dictionary:
	var first_outcome := GameBootstrap.assemble()
	var second_outcome := GameBootstrap.assemble()
	var passed: Variant = first_outcome.get("success", false) and second_outcome.get("already_assembled", false) \
		and GameBootstrap.magic_registry() != null
	return { "test": "TC-M3-06: 装配幂等（registry 唯一 + 重复装配零开销）", "passed": passed }
