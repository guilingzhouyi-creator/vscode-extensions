# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_gacha_wish.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 17 货币祈愿抽奖与保底伪随机 (Gacha Wish Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_gacha_wish 测试契约
# ==============================================================================

## TestGachaDomain：单元测试：领域 17 货币祈愿抽奖与保底伪随机 (Gacha Wish Tests)
class_name TestGachaDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results := []
	results.append(test_pity_rate_escalation())
	results.append(test_hard_pity_guarantee())
	results.append(test_multi_pull_execution())
	results.append(test_banner_rollback_on_refund())
	results.append(test_banner_restore_guard())

	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	return { "domain": "Domain 17: 货币抽奖与保底伪随机", "all_passed": all_passed, "results": results }

## 执行测试断言：test_pity_rate_escalation
static func test_pity_rate_escalation() -> Dictionary:
	var base_rate = GachaProbabilitySolver.calculate_current_5star_rate(10)
	var soft_rate = GachaProbabilitySolver.calculate_current_5star_rate(75)
	var hard_rate = GachaProbabilitySolver.calculate_current_5star_rate(90)
	var passed: Variant = (base_rate == 0.006) and (soft_rate > 0.20) and (hard_rate == 1.0)
	return { "test": "TC-GACHA-01: 软保底递增与 90 抽硬保底 100% 概率", "passed": passed }

## 执行测试断言：test_hard_pity_guarantee
static func test_hard_pity_guarantee() -> Dictionary:
	var banner := GachaBannerAggregate.new()
	banner.current_pity_count = 89
	var call_outcome = GachaProbabilitySolver.roll_single_draw(banner)
	var passed: Variant = (call_outcome.rarity == 5) and (banner.current_pity_count == 0)
	return { "test": "TC-GACHA-02: 命中 5 星后重置保底计数器", "passed": passed }

## 执行测试断言：test_multi_pull_execution
static func test_multi_pull_execution() -> Dictionary:
	var banner := GachaBannerAggregate.new()
	var wallet := CharacterWalletEntity.new()
	wallet.gold = 5000
	var inv := WearableInventoryAggregate.new()
	var chest := ItemEntity.new()
	chest.category = "ARMOR_EQUIPMENT"
	chest.volume_slots = 20
	inv.equip_item("CHEST", chest)
	var catalog := ItemLoaderPipeline.build_catalog_from_config()

	var call_outcome = GachaExecutionService.execute_multi_pull(banner, wallet, inv, 10, catalog)
	# 掉落物品按注册表三元组实例化：template_id 落 canonical_id，原型体积为正
	var template_passed = inv.storage_items.size() == 10 \
		and call_outcome.granted_count == 10 and call_outcome.grant_failed_count == 0
	for stored in inv.storage_items:
		if not str(stored.template_id).begins_with("KALAR:") or stored.volume_slots <= 0:
			template_passed = false
			break
	var passed: Variant = call_outcome.success and (call_outcome.drops.size() == 10) and template_passed
	return { "test": "TC-GACHA-03: 十连祈愿扣款与注册表三元组掉落实例化入包", "passed": passed }

## 十连失败整批退款时 banner 保底进度必须整面回滚——
## 防止「退款后保底进度依然累积」（确保 pity/歪率锁存随事务原子回滚）
static func test_banner_rollback_on_refund() -> Dictionary:
	var banner := GachaBannerAggregate.new()
	# 预置接近硬保底进度：若失败退款后进度仍保留，玩家可零成本把保底堆满
	banner.total_lifetime_pulls = 89
	banner.current_pity_count = 89
	banner.is_next_guaranteed_up = true
	var wallet := CharacterWalletEntity.new()
	wallet.gold = 2000
	# 裸身零容量：全部掉落无法入包 → grant_failed_count > 0 → 整批退款
	var inv := WearableInventoryAggregate.new()
	var catalog := ItemLoaderPipeline.build_catalog_from_config()

	var call_outcome = GachaExecutionService.execute_multi_pull(banner, wallet, inv, 10, catalog)
	var rollback_passed: Variant = (not call_outcome.success) \
		and call_outcome.error_code == "REWARD_COMMIT_FAILED" \
		and banner.total_lifetime_pulls == 89 \
		and banner.current_pity_count == 89 \
		and banner.is_next_guaranteed_up == true \
		and wallet.gold == 2000 \
		and inv.storage_items.is_empty()
	return { "test": "TC-GACHA-04: 十连失败退款保底整面回滚（阻断异常刷保底）", "passed": rollback_passed }

## 防御性加固：快照跨池防串扰校验、空值短路保护与数值下限钳制
static func test_banner_restore_guard() -> Dictionary:
	var second_operand := GachaBannerAggregate.new()
	second_operand.banner_id = "BANNER_TEST_A"
	second_operand.current_pity_count = 50
	second_operand.total_lifetime_pulls = 100
	second_operand.is_next_guaranteed_up = true

	# 1. 跨池快照注入应当被拒绝
	var alien_snapshot := {
		"banner_id": "BANNER_TEST_B",
		"current_pity_count": 10,
		"total_lifetime_pulls": 20,
		"is_next_guaranteed_up": false
	}
	second_operand.restore_progress(alien_snapshot)
	var cross_pool_rejected: Variant = (second_operand.current_pity_count == 50 and second_operand.total_lifetime_pulls == 100 and second_operand.is_next_guaranteed_up == true)

	# 2. 空快照/null 保持幂等
	second_operand.restore_progress({})
	var empty_safe: Variant = (second_operand.current_pity_count == 50 and second_operand.total_lifetime_pulls == 100)

	# 3. 负数快照安全归零
	var dirty_snapshot := {
		"banner_id": "BANNER_TEST_A",
		"current_pity_count": -99,
		"total_lifetime_pulls": -50,
		"is_next_guaranteed_up": false
	}
	second_operand.restore_progress(dirty_snapshot)
	var clamped_non_negative: Variant = (second_operand.current_pity_count == 0 and second_operand.total_lifetime_pulls == 0 and second_operand.is_next_guaranteed_up == false)

	# 4. 反序列化负数成本与负数保底防御钳制
	var des_banner := GachaBannerAggregate.deserialize({
		"cost_per_pull_gold": -500,
		"cost_per_pull_crystals": -10,
		"current_pity_count": -5
	})
	var des_clamped: Variant = (des_banner.cost_per_pull_gold == 0 and des_banner.cost_per_pull_crystals == 0 and des_banner.current_pity_count == 0)

	var passed: Variant = cross_pool_rejected and empty_safe and clamped_non_negative and des_clamped
	return { "test": "TC-GACHA-05: 保底快照跨池防串扰、空值短路与反序列化非负钳制", "passed": passed }
