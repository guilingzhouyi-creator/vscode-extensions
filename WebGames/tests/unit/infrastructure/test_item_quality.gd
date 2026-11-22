# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_item_quality.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - 物品品质等级统一度量标准单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_item_quality 测试契约
# ==============================================================================

## TestItemQualityDomain：卡拉尔世界引擎 (Kalar World Engine) - 物品品质等级统一度量标准单元测试
class_name TestItemQualityDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "物品品质等级统一度量标准"

	results.append(_test_tier_monotonic_sequence())
	results.append(_test_mythic_interval_semantics())
	results.append(_test_unique_mapping())
	results.append(_test_no_tier_inversion())
	results.append(_test_config_completeness_and_fallback())
	results.append(_test_extension_constraint())
	# 装配期单例复用
	results.append(_test_singleton_registry_reuse())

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

## TC-ITEM-QT-01: 六档主品质单调序列（普通→精品→史诗→传奇→神话→古代，等级值严格单调 1~6）
static func _test_tier_monotonic_sequence() -> Dictionary:
	var levels := [
		ItemQualitySnapshot.tier_to_level(ItemQualitySnapshot.QualityTier.COMMON),
		ItemQualitySnapshot.tier_to_level(ItemQualitySnapshot.QualityTier.FINE),
		ItemQualitySnapshot.tier_to_level(ItemQualitySnapshot.QualityTier.EPIC),
		ItemQualitySnapshot.tier_to_level(ItemQualitySnapshot.QualityTier.LEGENDARY),
		ItemQualitySnapshot.tier_to_level(ItemQualitySnapshot.QualityTier.MYTHIC),
		ItemQualitySnapshot.tier_to_level(ItemQualitySnapshot.QualityTier.ANCIENT),
	]
	var strict_monotonic := levels == [1, 2, 3, 4, 5, 6]
	var registry := QualityTierRegistry.new()
	registry.reload_configuration()
	var passed: Variant = strict_monotonic and registry.is_ready() and (registry.get_tier_baseline(ItemQualitySnapshot.QualityTier.MYTHIC).size() > 0)
	return {
		"test": "TC-ITEM-QT-01: 六档主品质单调序列（普通→古代等级值严格递增 1~6）",
		"passed": passed
	}

## TC-ITEM-QT-02: 神话级内部区间端点语义（准神器=低端边界、真神器=高端边界，二者仅存在于神话级内）
static func _test_mythic_interval_semantics() -> Dictionary:
	var registry := QualityTierRegistry.new()
	registry.reload_configuration()
	var resolver := ItemQualityResolver.new(registry)
	var quasi := resolver.resolve("KALAR:EQUIP:WEAPON:QUASI_BLADE",
		ItemQualitySnapshot.QualityTier.MYTHIC, ItemQualitySnapshot.MythicInterval.QUASI_ARTIFACT)
	var true_outcome := resolver.resolve("KALAR:EQUIP:WEAPON:TRUE_BLADE",
		ItemQualitySnapshot.QualityTier.MYTHIC, ItemQualitySnapshot.MythicInterval.TRUE_ARTIFACT)
	var quasi_passed: bool = quasi.get("success", false) and int(quasi.get("tier", -1)) == ItemQualitySnapshot.QualityTier.MYTHIC
	var true_passed: bool = true_outcome.get("success", false) and int(true_outcome.get("mythic_interval", -1)) == ItemQualitySnapshot.MythicInterval.TRUE_ARTIFACT
	var endpoint_order_passed: bool = float(true_outcome.get("strength_weight", 0.0)) > float(quasi.get("strength_weight", 0.0))
	var passed: Variant = quasi_passed and true_passed and endpoint_order_passed
	return {
		"test": "TC-ITEM-QT-02: 神话区间端点语义（准神器低端/真神器高端，真神器权重 > 准神器）",
		"passed": passed
	}

## TC-ITEM-QT-03: 唯一映射（每物品恰好一个主品质 + 至多一个区间端点；六档配置唯一无重复）
static func _test_unique_mapping() -> Dictionary:
	var registry := QualityTierRegistry.new()
	registry.reload_configuration()
	var tiers_config: Dictionary = GameConfig.get_dict("domains.quality_tiers", "tiers", {})
	var tier_keys_unique: bool = tiers_config.size() == 6
	var resolver := ItemQualityResolver.new(registry)
	var first := resolver.resolve("KALAR:EQUIP:WEAPON:UNIQUE_SWORD",
		ItemQualitySnapshot.QualityTier.EPIC, ItemQualitySnapshot.MythicInterval.NONE)
	var second := resolver.resolve("KALAR:EQUIP:WEAPON:UNIQUE_SWORD",
		ItemQualitySnapshot.QualityTier.EPIC, ItemQualitySnapshot.MythicInterval.NONE)
	var snapshot_bundle: Dictionary = first.get("snapshot", {})
	var one_primary_tier: bool = str(first.get("canonical_id", "")) == "KALAR:EQUIP:WEAPON:UNIQUE_SWORD" \
		and int(snapshot_bundle.get("tier", -1)) == ItemQualitySnapshot.QualityTier.EPIC \
		and int(snapshot_bundle.get("mythic_interval", -1)) == ItemQualitySnapshot.MythicInterval.NONE
	var passed: Variant = tier_keys_unique and first.get("success", false) and second.get("success", false) and one_primary_tier
	return {
		"test": "TC-ITEM-QT-03: 唯一映射（六档配置唯一，物品恰好一个主品质 + 至多一个区间端点）",
		"passed": passed
	}

## TC-ITEM-QT-04: 禁跨级倒置（真实配置等级值严格连续递增 1~6，断裂/倒置即红）
static func _test_no_tier_inversion() -> Dictionary:
	var tiers_config: Dictionary = GameConfig.get_dict("domains.quality_tiers", "tiers", {})
	var levels: Array[int] = []
	for tier_key in tiers_config:
		levels.append(int(tiers_config[tier_key].get("level", 0)))
	levels.sort()
	var consecutive := true
	for slot_index in range(levels.size()):
		if levels[slot_index] != slot_index + 1:
			consecutive = false
			break
	var registry := QualityTierRegistry.new()
	registry.reload_configuration()
	var passed: Variant = consecutive and registry.is_ready()
	return {
		"test": "TC-ITEM-QT-04: 禁跨级倒置（六档等级值严格连续递增 1~6，倒置/断裂即校验失败）",
		"passed": passed
	}

## TC-ITEM-QT-05: 配置完整与安全默认值（必需表可加载；未登记品质不产生基线消费，强度默认 1.0）
static func _test_config_completeness_and_fallback() -> Dictionary:
	var registry := QualityTierRegistry.new()
	registry.reload_configuration()
	var resolver := ItemQualityResolver.new(registry)
	var rejected := resolver.resolve("KALAR:EQUIP:WEAPON:GHOST_TIER",
		99, ItemQualitySnapshot.MythicInterval.NONE)
	var rejected_passed: bool = not rejected.get("success", true) and str(rejected.get("code", "")) == "UNREGISTERED_TIER"
	var fallback: float = resolver.get_strength_weight("KALAR:EQUIP:WEAPON:GHOST_TIER",
		99, ItemQualitySnapshot.MythicInterval.NONE)
	var fallback_passed: bool = is_equal_approx(fallback, 1.0)
	var passed: Variant = registry.is_ready() and rejected_passed and fallback_passed
	return {
		"test": "TC-ITEM-QT-05: 配置完整与安全默认值（未登记品质拒绝 + 强度基线默认 1.0 不抛 Fatal）",
		"passed": passed
	}

## TC-ITEM-QT-06: 扩展受限（非神话级携带区间端点被拒；新物品必须映射主品质，禁绕过/重定义）
static func _test_extension_constraint() -> Dictionary:
	var registry := QualityTierRegistry.new()
	registry.reload_configuration()
	var resolver := ItemQualityResolver.new(registry)
	var cross_tier := resolver.resolve("KALAR:EQUIP:WEAPON:CROSS_INTERVAL",
		ItemQualitySnapshot.QualityTier.LEGENDARY, ItemQualitySnapshot.MythicInterval.TRUE_ARTIFACT)
	var cross_passed: bool = not cross_tier.get("success", true) and str(cross_tier.get("code", "")) == "INTERVAL_OUTSIDE_MYTHIC"
	var no_declaration := resolver.resolve("KALAR:EQUIP:WEAPON:NO_DECLARATION",
		0, ItemQualitySnapshot.MythicInterval.NONE)
	var no_decl_passed: bool = not no_declaration.get("success", true) and str(no_declaration.get("code", "")) == "UNREGISTERED_TIER"
	var passed: Variant = cross_passed and no_decl_passed
	return {
		"test": "TC-ITEM-QT-06: 扩展受限（跨级区间端点/未登记品质拒绝，特殊物品仅既有标准内扩展）",
		"passed": passed
	}

## QualityTierRegistry 装配期单例复用——
## GameBootstrap.quality_tier_registry() 多次调用返回同一就绪实例；ItemInstanceFactory
## build_instance 不传 registry（默认单例）时品质快照与显式注入单例产出一致。
static func _test_singleton_registry_reuse() -> Dictionary:
	var registry_first: QualityTierRegistry = GameBootstrap.quality_tier_registry()
	var registry_second: QualityTierRegistry = GameBootstrap.quality_tier_registry()
	var reuse_passed: bool = registry_first != null and registry_first == registry_second and registry_first.is_ready()

	# 工厂发放：同一 proto 经「显式单例注入」与「缺省默认单例」产出等价品质快照
	var catalog := GameBootstrap.catalog()
	var proto: ItemRegistryCatalog.ItemPrototypeTemplate = catalog.get_prototype("KALAR:EQUIP:WEAPON_BLADE:MITHRIL_LONGSWORD")
	var snapshot_passed := true
	if proto != null and proto.quality_tier > 0:
		var item_explicit := ItemInstanceFactory.build_instance(proto, "显式单例", "GRANT_A_", "", registry_first)
		var item_default := ItemInstanceFactory.build_instance(proto, "缺省单例", "GRANT_B_")
		var local_entry: Dictionary = item_explicit.quality_snapshot
		var next_sb: Dictionary = item_default.quality_snapshot
		snapshot_passed = (not local_entry.is_empty()) and local_entry.get("tier", -1) == next_sb.get("tier", -2) \
			and local_entry.get("strength_weight", -1.0) == next_sb.get("strength_weight", -2.0)

	var passed: Variant = reuse_passed and snapshot_passed
	return {
		"test": "TC-ITEM-QT-07: 品质注册表单例复用 + 工厂发放快照等价（显式/默认一致）",
		"passed": passed
	}
