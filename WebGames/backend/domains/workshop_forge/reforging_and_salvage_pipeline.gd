# ==============================================================================
# 模块归属: 业务领域层 (Domains · 经济、交易与物流集群 (Economy & Trade))
# 文件路径: res://backend/domains/workshop_forge/reforging_and_salvage_pipeline.gd
# 架构定位: Business Pipeline / Transaction Safe Orchestrator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: currency_economy | 配置:
# config/domains/workshop.json | 信号: EventBus 领域广播
# 职责说明: 词条洗练随机重掷与装备分解返还强化材料与金币 词条池/返还率由 config/domains/workshop.json 驱动，文案由
# narratives/workshop.json 驱动。
# 退出语义与设计依据: 业务域第一性原理 / 架构设计规范
# ==============================================================================

## ReforgingAndSalvagePipeline：Business Pipeline / Transaction Safe Orchestrator
class_name ReforgingAndSalvagePipeline extends RefCounted

const DEFAULT_REFORGE_AFFIX_COUNT: int = 2
const DEFAULT_LOCK_CRYSTAL_COST: int = 1
const DEFAULT_STAT_MIN: float = 2.0
const DEFAULT_STAT_MAX: float = 8.0
const DEFAULT_SLASH_MIN: float = 0.05
const DEFAULT_SLASH_MAX: float = 0.20
const DEFAULT_MANA_MIN: float = 0.05
const DEFAULT_MANA_MAX: float = 0.15

## 洗练词缀池（domains.workshop reforge/pool 配置驱动）
static func _pool() -> Array:
	return GameConfig.get_array(GameConfigTables.DOMAINS_WORKSHOP, "reforge/pool", [
		{"bonus_str": [DEFAULT_STAT_MIN, DEFAULT_STAT_MAX]},
		{"bonus_int": [DEFAULT_STAT_MIN, DEFAULT_STAT_MAX]},
		{"bonus_agi": [DEFAULT_STAT_MIN, DEFAULT_STAT_MAX]},
		{"slash_boost": [DEFAULT_SLASH_MIN, DEFAULT_SLASH_MAX]},
		{"mana_efficiency": [DEFAULT_MANA_MIN, DEFAULT_MANA_MAX]}
	])

## rng 为空时回退共享实例；传入实例即可复现洗练结果。
## 空词缀池时跳过生成而非崩溃（原实现 randi() % 0 会直接报错）
## 锁定重掷契约：lock_count > 0 表示锁定前 N 条既有词缀（保护符/魔单晶
## 消耗按配置收取并在同一事务内扣除），其余槽位重掷；余额不足拒绝且不改动物品。
static func reforge_affixes(
	equipment_item: ItemEntity,
	lock_count: int = 0,
	rng: DeterministicRNG = null,
	wallet: CharacterWalletEntity = null
) -> Dictionary:
	if equipment_item == null:
		return {"success": false, "error_code": "MISSING_CONTEXT"}
	var existing_affixes: Array = equipment_item.affix_sockets.get("dynamic_affixes", [])
	if lock_count < 0 or lock_count > existing_affixes.size():
		return {"success": false, "error_code": "INVALID_LOCK_COUNT"}
	var affix_count := GameConfig.get_int(GameConfigTables.DOMAINS_WORKSHOP, "reforge/affix_count", DEFAULT_REFORGE_AFFIX_COUNT)
	var roll_slots := affix_count - lock_count
	if roll_slots <= 0:
		# 锁定数覆盖全部词缀槽 → 无任何可重掷槽位，属调用方参数错误，拒绝且不扣费
		return {"success": false, "error_code": "INVALID_LOCK_COUNT"}
	if lock_count > 0:
		# 保护符/守护石消耗完整扣费：按配置每锁一条收取魔单晶，同一事务内扣除
		if wallet == null:
			return {"success": false, "error_code": "MISSING_CONTEXT"}
		var lock_cost_per := GameConfig.get_int(GameConfigTables.DOMAINS_WORKSHOP, "reforge/lock_cost_mana_monocrystals", DEFAULT_LOCK_CRYSTAL_COST)
		var total_lock_cost := lock_cost_per * lock_count
		if wallet.mana_monocrystals < total_lock_cost:
			return {"success": false, "error_code": "INSUFFICIENT_RESOURCES"}
		var payment_result := wallet.apply_transaction({"mana_monocrystals": - total_lock_cost}, true)
		if not payment_result.get("success", false):
			return {"success": false, "error_code": payment_result.get("error_code", "INSUFFICIENT_RESOURCES")}
	var reforge_rng := DeterministicRNG.resolve(rng)
	var pool: Array = _pool()
	# 锁定前 lock_count 条既有词缀原样保留，未锁定槽位重掷
	var new_affixes: Array = existing_affixes.slice(0, lock_count) if lock_count > 0 else []
	for slot_index in range(roll_slots):
		var picked: Variant = reforge_rng.pick(pool)
		if picked == null:
			continue
		var crafted := _craft_affix_from_entry(picked as Dictionary, reforge_rng)
		new_affixes.append(crafted)

	equipment_item.affix_sockets["dynamic_affixes"] = new_affixes

	EventBusCore.get_instance().emit_narrative_by_key(
		"workshop/reforge_success", "economy", [equipment_item.custom_name, new_affixes.size()]
	)
	return {"success": true, "affixes": new_affixes, "locked_count": lock_count}

## 按词条配置范围随机采样或直接赋值生成单条重铸词条属性
static func _craft_affix_from_entry(entry: Dictionary, reforge_rng: DeterministicRNG) -> Dictionary:
	var crafted := {}
	for attribute_key in entry:
		var attribute_range: Variant = entry[attribute_key]
		if attribute_range is Array and attribute_range.size() == 2:
			crafted[attribute_key] = reforge_rng.randf_range(float(attribute_range[0]), float(attribute_range[1]))
		else:
			crafted[attribute_key] = attribute_range
	return crafted

## 装备分解：锁定态拦截 → 原子移除（失败回滚库存快照）→ 返还材料金币并记物品销毁遥测
static func salvage_equipment(
	equipment_item: ItemEntity,
	wallet: CharacterWalletEntity,
	inventory: WearableInventoryAggregate,
	library: AccountItemLibrary = null
) -> Dictionary:
	# 1. 校验上下文与锁定状态，记录库存快照后移除待分解装备
	if equipment_item == null or wallet == null or inventory == null:
		return {"success": false, "error_code": "MISSING_CONTEXT"}
	if equipment_item.container_state == "LOCKED":
		return {"success": false, "error_code": "ITEM_LOCKED"}
	var inventory_snapshot := inventory.snapshot()
	var remove_outcome := inventory.remove_owned_item(equipment_item)
	if remove_outcome == WearableInventoryAggregate.RemovalOutcome.NOT_FOUND:
		return {"success": false, "error_code": "ITEM_NOT_IN_INVENTORY"}
	if remove_outcome == WearableInventoryAggregate.RemovalOutcome.UNEQUIPPED_SLOT:
		equipment_item.container_state = "DESTROYED"
	if library != null and not equipment_item.template_id.is_empty():
		ItemStatisticsSolver.record_item_event(library, ItemStatisticsSolver.EVENT_ITEM_DESTROYED, equipment_item.template_id, 1, null, null, {
			"transaction_id": equipment_item.item_id
		})

	# 2. 计算返还铜币与魔晶并入账；入账失败时按快照恢复库存
	var refund_rate := clampf(GameConfig.get_float("domains.workshop", "salvage/refund_rate", 0.5), 0.0, 1.0)
	var gold_rate := GameConfig.get_int("domains.currency", "rates/gold", 10000)
	var refund_copper := int(equipment_item.market_base_price * gold_rate * refund_rate)
	var enhance_level: int = int(equipment_item.combat_metrics.get("enhance_level", 0))
	var divisor := maxf(1.0, GameConfig.get_float("domains.workshop", "salvage/crystal_divisor", 3.0))
	var refunded_crystals := int(floor(float(enhance_level) / divisor))
	var wallet_result := wallet.apply_transaction({"copper": refund_copper, "mana_monocrystals": refunded_crystals})
	if not wallet_result.get("success", false):
		inventory.restore(inventory_snapshot)
		return {"success": false, "error_code": "SALVAGE_NOT_ATOMIC"}

	EventBusCore.get_instance().emit_narrative_by_key(
		"workshop/salvage_success", "economy", [equipment_item.custom_name, refund_copper, refunded_crystals]
	)
	return {"success": true, "refund_copper": refund_copper, "refund_crystals": refunded_crystals}
