# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_workshop_forge.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 单元测试：领域 19 工坊锻造与符文强化重铸 (Workshop Forge Tests)
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_workshop_forge 测试契约
# ==============================================================================

## TestWorkshopForgeDomain：单元测试：领域 19 工坊锻造与符文强化重铸 (Workshop Forge Tests)
class_name TestWorkshopForgeDomain extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results := []
	results.append(test_equipment_enhancement())
	results.append(test_socket_inscription())
	results.append(test_salvage_equipment())
	results.append(test_reforge_lock_cost_closure())

	var all_passed := true
	for case_outcome in results:
		if not case_outcome.get("passed", false):
			all_passed = false
			break
	return {"domain": "Domain 19: 工坊锻造与符文强化重铸", "all_passed": all_passed, "results": results}

## 执行测试断言：test_equipment_enhancement
static func test_equipment_enhancement() -> Dictionary:
	var entry_item := ItemEntity.new()
	entry_item.custom_name = "誓约之剑"
	entry_item.combat_metrics["enhance_level"] = 0
	entry_item.combat_metrics["edge_sharpness"] = 1.0

	var wallet := CharacterWalletEntity.new()
	wallet.gold = 500

	# +1 成功率 100%
	var call_outcome = EquipmentEnhancementSolver.attempt_enhancement(entry_item, wallet)
	var passed = call_outcome.success and (entry_item.combat_metrics["enhance_level"] == 1) and (entry_item.combat_metrics["edge_sharpness"] == 1.10)
	return {"test": "TC-FORGE-01: +1 强化确定性成功与锋利度阶梯提升", "passed": passed}

## 执行测试断言：test_socket_inscription
static func test_socket_inscription() -> Dictionary:
	var entry_item := ItemEntity.new()
	entry_item.custom_name = "秘术法杖"
	entry_item.affix_sockets["total_sockets"] = 2
	entry_item.affix_sockets["imprinted_runes"] = []

	var insert_outcome = SocketInscriptionService.inscribe_rune(entry_item, "RUNE_ARCANE")
	var runes: Array = entry_item.affix_sockets["imprinted_runes"]
	var passed = insert_outcome.success and (runes.size() == 1) and (runes[0] == "RUNE_ARCANE")
	return {"test": "TC-FORGE-02: 装备孔位符文镶嵌与铭刻", "passed": passed}

## 执行测试断言：test_salvage_equipment
static func test_salvage_equipment() -> Dictionary:
	var entry_item := ItemEntity.new()
	entry_item.custom_name = "粗制铁剑"
	entry_item.market_base_price = 10
	var wallet := CharacterWalletEntity.new()
	var inv := WearableInventoryAggregate.new()
	# 裸身容量默认为 0；分解前先提供最小合法仓储容量。
	inv.baseline_capacity = 1
	inv.add_item(entry_item)

	var sal_outcome = ReforgingAndSalvagePipeline.salvage_equipment(entry_item, wallet, inv)
	var passed = sal_outcome.success and (inv.storage_items.size() == 0) and (wallet.copper == 50000)
	return {"test": "TC-FORGE-03: 装备分解材料与熔铸货币返还", "passed": passed}

## 执行测试断言：test_reforge_lock_cost_closure
static func test_reforge_lock_cost_closure() -> Dictionary:
	# 事务一致性：lock_count > 0 时保护符/魔单晶消耗在同一事务内扣除；
	# 余额不足拒绝且不改动物品（词缀保持原样、钱包不扣）
	var entry_item := ItemEntity.new()
	entry_item.custom_name = "实验法杖"
	entry_item.affix_sockets["dynamic_affixes"] = [
		{"bonus_int": 4.0},
		{"mana_efficiency": 0.10}
	]
	var wallet := CharacterWalletEntity.new()
	wallet.mana_monocrystals = 3
	var rng := DeterministicRNG.from_seed(20240902)

	# 余额充足：锁定 1 条 → 扣 1 魔单晶，锁定词缀保留、其余重掷
	var passed_outcome = ReforgingAndSalvagePipeline.reforge_affixes(entry_item, 1, rng, wallet)
	var passed_passed = passed_outcome.get("success", false) \
		and (wallet.mana_monocrystals == 2) \
		and (entry_item.affix_sockets["dynamic_affixes"].size() == 2) \
		and (entry_item.affix_sockets["dynamic_affixes"][0] == {"bonus_int": 4.0})

	# 余额不足：锁定 5 条（费用超余额）→ INSUFFICIENT_RESOURCES，钱包与词缀均不变
	var poor := CharacterWalletEntity.new()
	poor.mana_monocrystals = 0
	var before := entry_item.serialize()
	var deny_outcome = ReforgingAndSalvagePipeline.reforge_affixes(entry_item, 1, rng, poor)
	var deny_passed = (not deny_outcome.get("success", true)) \
		and deny_outcome.get("error_code", "") == "INSUFFICIENT_RESOURCES" \
		and (poor.mana_monocrystals == 0) \
		and (entry_item.serialize() == before)
	return {
		"test": "TC-FORGE-04: 重铸锁定消耗事务（同事务扣魔单晶/余额不足拒绝不改物）",
		"passed": passed_passed and deny_passed
	}
