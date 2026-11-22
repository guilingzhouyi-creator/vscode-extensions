# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_matter_disposal.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 34 物质守恒与销毁系统单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_matter_disposal 测试契约
# ==============================================================================

## TestMatterDisposalDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 34 物质守恒与销毁系统单元测试
class_name TestMatterDisposalDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var had_overlay := GameConfig.has_active_mod_overlay()
	if not had_overlay:
		TestCase.mount_official_kalar_for_test()
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 34: 物质守恒与熔炉焚化处置系统"

	results.append(_test_no_facility_deletion_prohibition())
	results.append(_test_furnace_disposal_and_residue_generation())
	results.append(_test_valuable_item_security_lock())
	results.append(_test_locked_container_state_rejection())
	# 多产量逐件守恒
	results.append(_test_multi_yield_mass_conservation())
	# 穿戴销毁失败对称回滚
	results.append(_test_equipped_destroy_rollback_symmetry())
	# 装备销毁后增量负重缓存必须与地面真值一致（防旁路直写失配）
	results.append(_test_equipped_destroy_weight_cache_consistency())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	if not had_overlay:
		TestCase.unmount_mod_overlay_for_test()
	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

static func _test_no_facility_deletion_prohibition() -> Dictionary:
	var entry_item := ItemEntity.new()
	entry_item.item_id = "OLD_RAGS"
	entry_item.custom_name = "破损布衣"

	# 无设施直接在背包中删除 -> 拦截 (NO_DISPOSAL_FACILITY)
	var call_outcome = MatterDisposalSolver.execute_disposal(Vector2.ZERO, null, entry_item)
	var passed: Variant = (not call_outcome.success) and (call_outcome.error_code == "NO_DISPOSAL_FACILITY")
	return {
		"test": "TC-DISPOSAL-01: 严格物质守恒，严禁背包凭空原地删除物品",
		"passed": passed
	}

static func _test_furnace_disposal_and_residue_generation() -> Dictionary:
	var chest := ItemEntity.new()
	chest.category = "ARMOR_EQUIPMENT"
	chest.volume_slots = 10
	var inv := WearableInventoryAggregate.new()
	inv.equip_item("CHEST", chest)

	var sword := ItemEntity.new()
	sword.item_id = "RUSTY_SWORD"
	sword.custom_name = "生锈铁剑"
	sword.mass_kg = 3.0
	inv.add_item(sword)

	var furnace := ItemDisposalFacilityDTO.new(ItemDisposalFacilityDTO.DisposalMethod.TOWN_HIGH_HEAT_FURNACE, Vector2(2, 2), 3.0)

	var call_outcome = DisposalPipeline.process_item_disposal(Vector2(2, 2), furnace, inv, "RUSTY_SWORD")

	# 原物品被移除，生成了炉渣与魔素尘埃
	var has_slag := false
	var has_dust := false
	for iteration_entry in inv.storage_items:
		if iteration_entry is ItemEntity:
			if iteration_entry.item_id == "MATERIAL_SLAG_ASH": has_slag = true
			if iteration_entry.item_id == "MATERIAL_MANA_DUST": has_dust = true

	var passed: Variant = call_outcome.success and has_slag and has_dust
	return {
		"test": "TC-DISPOSAL-02: 城镇熔炉物理焚化与炉渣尘埃残渣质量守恒产出",
		"passed": passed
	}

static func _test_locked_container_state_rejection() -> Dictionary:
	# 安全约束：container_state == LOCKED 的锁定物品严禁销毁（与分解/追缴同语义）
	var locked_item := ItemEntity.new()
	locked_item.item_id = "LOCKED_RELIC"
	locked_item.custom_name = "已锁定圣遗物"
	locked_item.container_state = "LOCKED"
	var inv := WearableInventoryAggregate.new()
	inv.baseline_capacity = 2
	inv.add_item(locked_item)
	# add_item 会把 container_state 归一为 INVENTORY；锁定语义须在入仓后显式置回
	locked_item.container_state = "LOCKED"
	var furnace := ItemDisposalFacilityDTO.new(ItemDisposalFacilityDTO.DisposalMethod.TOWN_HIGH_HEAT_FURNACE, Vector2.ZERO, 3.0)

	var call_outcome = DisposalPipeline.process_item_disposal(Vector2.ZERO, furnace, inv, "LOCKED_RELIC")

	var passed: Variant = (not call_outcome.success) and (call_outcome.error_code == "ITEM_LOCKED") \
		and (inv.storage_items.size() == 1) \
		and (inv.storage_items[0].item_id == "LOCKED_RELIC")
	return {
		"test": "TC-DISPOSAL-04: LOCKED 容器状态物品销毁拦截（清单4 锁定拦截校验）",
		"passed": passed
	}

static func _test_valuable_item_security_lock() -> Dictionary:
	var god_sword := ItemEntity.new()
	god_sword.item_id = "SWORD_PLUS_7"
	god_sword.custom_name = "誓约胜利之剑+7"
	god_sword.combat_metrics["enhance_level"] = 7 # +7 高阶强化

	var furnace := ItemDisposalFacilityDTO.new(ItemDisposalFacilityDTO.DisposalMethod.TOWN_HIGH_HEAT_FURNACE, Vector2.ZERO, 3.0)

	# 未输入密码 -> 拦截 (VALUABLE_LOCK_ACTIVE)
	var outcome_locked = MatterDisposalSolver.execute_disposal(Vector2.ZERO, furnace, god_sword, "")
	# 输入正确确认口令 -> 允许熔毁
	var outcome_unlocked = MatterDisposalSolver.execute_disposal(Vector2.ZERO, furnace, god_sword, "CONFIRM_DESTROY")

	var passed: Variant = (not outcome_locked.success) and (outcome_locked.error_code == "VALUABLE_LOCK_ACTIVE") and outcome_unlocked.success
	return {
		"test": "TC-DISPOSAL-03: +7 高阶贵重物品二次安全口令防误销毁锁",
		"passed": passed
	}

## 多产量逐件守恒——
## 产物实例数 == yield_*_count == FORGED 台账记账数（大质量输入保证 slag_count ≥ 2）。
static func _test_multi_yield_mass_conservation() -> Dictionary:
	var inv := WearableInventoryAggregate.new()
	# 穿戴护甲扩容，为多件产物提供储物空间（10kg 剑 → 16 slag + 10 dust = 26 件需 ≥26 格）
	var chest := ItemEntity.new()
	chest.category = "ARMOR_EQUIPMENT"
	chest.volume_slots = 40
	inv.equip_item("CHEST", chest)

	var sword := ItemEntity.new()
	sword.item_id = "HEAVY_GREATSWORD"
	sword.custom_name = "重型巨剑"
	sword.mass_kg = 10.0
	sword.template_id = "KALAR:EQUIP:WEAPON_BLADE:HEAVY_GREATSWORD"
	inv.add_item(sword)

	var furnace := ItemDisposalFacilityDTO.new(ItemDisposalFacilityDTO.DisposalMethod.TOWN_HIGH_HEAT_FURNACE, Vector2(2, 2), 3.0)
	var library := AccountItemLibrary.new("ACC_CONSERVE")
	# 签名：(pos, facility, inventory, item_id, passcode="", library=null, loadout=null)
	var call_outcome = DisposalPipeline.process_item_disposal(Vector2(2, 2), furnace, inv, "HEAVY_GREATSWORD", "", library)

	var slag_count := 0
	var dust_count := 0
	if call_outcome.get("success", false):
		for iteration_entry in inv.storage_items:
			if iteration_entry is ItemEntity:
				if iteration_entry.item_id == "MATERIAL_SLAG_ASH":
					slag_count += 1
				elif iteration_entry.item_id == "MATERIAL_MANA_DUST":
					dust_count += 1

	var forge_passed := false
	if call_outcome.get("success", false):
		var stats = ItemStatisticsSolver.query_account_item_stats(library, "KALAR:MATERIAL:DISPOSAL:SLAG_ASH")
		forge_passed = stats.found and int(stats.stats["current_quantity"]) == slag_count

	var passed: Variant = call_outcome.get("success", false) \
		and int(call_outcome.get("yield_slag_ash_count", 0)) >= 2 \
		and slag_count == int(call_outcome.get("yield_slag_ash_count", 0)) \
		and dust_count == int(call_outcome.get("yield_mana_dust_count", 0)) \
		and forge_passed
	return {
		"test": "TC-MATTER-05: 多件产物逐件守恒（实例数==yield 数==FORGED 记账数）",
		"passed": passed
	}

## 穿戴物品销毁产物回流失败——回滚必须对称：
## inventory 重建式恢复后 loadout 槽按 item_uid 回挂同一实例（确保双簿记同源且无 DESTROYED 残留）
static func _test_equipped_destroy_rollback_symmetry() -> Dictionary:
	var inv := WearableInventoryAggregate.new() # 裸身零容量：产物必然无法回流 → 触发整体回滚
	var loadout := EquipmentLoadoutAggregate.new()
	var sword := ItemEntity.new()
	sword.item_id = "RUSTY_SWORD"
	sword.custom_name = "生锈铁剑"
	sword.mass_kg = 3.0
	sword.item_uid = "M5_EQUIPPED_SWORD_UID_001" # 直挂槽位不经 add_item：显式 uid 供快照/反查可追溯
	# 同一实例双侧挂载（inventory.equipped_slots + loadout.slots），模拟真实穿戴双簿记；
	# 域内不变量：装备态物品不驻留 storage（避免恢复重建出同 uid 双实例）
	inv.equip_item("MAIN_HAND", sword)
	loadout.equip("MAIN_HAND", sword)
	var uid_before := sword.item_uid
	var furnace := ItemDisposalFacilityDTO.new(ItemDisposalFacilityDTO.DisposalMethod.TOWN_HIGH_HEAT_FURNACE, Vector2.ZERO, 3.0)

	var call_outcome = DisposalPipeline.process_item_disposal(Vector2.ZERO, furnace, inv, "RUSTY_SWORD", "", null, loadout)

	var inv_item := inv.find_item_by_item_uid(uid_before)
	var slot_item = loadout.slots.get("MAIN_HAND", null)
	var rollback_passed: Variant = (not call_outcome.success) \
		and call_outcome.error_code == "INVENTORY_CAPACITY_INSUFFICIENT" \
		and inv_item != null \
		and slot_item != null and slot_item.item_uid == uid_before \
		and slot_item == inv_item \
		and inv.equipped_slots.get("MAIN_HAND", null) == inv_item \
		and inv_item.container_state == "EQUIPPED"
	var no_product := true
	for iteration_entry in inv.storage_items:
		if iteration_entry is ItemEntity and (iteration_entry.item_id == "MATERIAL_SLAG_ASH" or iteration_entry.item_id == "MATERIAL_MANA_DUST"):
			no_product = false
			break
	var passed: Variant = rollback_passed and no_product
	return {
		"test": "TC-DISPOSAL-05: 穿戴销毁失败对称回滚（loadout 槽 uid 回挂与引用同源）",
		"passed": passed
	}

## 回归校验：装备销毁时必须同步维护增量负重缓存，
## 确保计算结果与 refresh_cached_metrics() 地面真值一致。
static func _test_equipped_destroy_weight_cache_consistency() -> Dictionary:
	var inv := WearableInventoryAggregate.new()
	var chest := ItemEntity.new()
	chest.category = "ARMOR_EQUIPMENT"
	chest.volume_slots = 40 # 为产物回流留足容量
	chest.mass_kg = 2.0
	inv.equip_item("CHEST", chest)

	var sword := ItemEntity.new()
	sword.item_id = "HEAVY_GREATSWORD"
	sword.mass_kg = 10.0
	sword.template_id = "KALAR:EQUIP:WEAPON_BLADE:HEAVY_GREATSWORD"
	inv.equip_item("MAIN_HAND", sword)

	var weight_with_sword := inv.calculate_total_weight() # 触发首次缓存刷新 = 12.0
	var furnace := ItemDisposalFacilityDTO.new(ItemDisposalFacilityDTO.DisposalMethod.TOWN_HIGH_HEAT_FURNACE, Vector2(2, 2), 3.0)
	var call_outcome = DisposalPipeline.process_item_disposal(Vector2(2, 2), furnace, inv, "HEAVY_GREATSWORD")

	var slot_cleared = inv.equipped_slots.get("MAIN_HAND", null) == null
	var weight_after := inv.calculate_total_weight() # 未主动刷新，验证增量扣减正确性
	inv.refresh_cached_metrics() # 地面真值：全量重算
	var ground_truth := inv.calculate_total_weight()

	var passed: Variant = call_outcome.get("success", false) \
		and slot_cleared \
		and is_equal_approx(weight_with_sword, 12.0) \
		and is_equal_approx(weight_after, ground_truth)
	return {
		"test": "TC-DISPOSAL-06: 装备销毁后增量负重缓存与地面真值一致（旁路直写回归）",
		"passed": passed
	}
