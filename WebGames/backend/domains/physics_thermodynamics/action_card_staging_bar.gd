# ==============================================================================
# 模块归属: 业务领域层 (Domains · 核心战斗与魔法集群 (Combat & Magic))
# 文件路径: res://backend/domains/physics_thermodynamics/action_card_staging_bar.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/combat.json | 信号: EventBus 领域广播
# 职责说明: 维护参与者手牌待发栏（Staging Bar）队列、容量上限与满载溢出缓冲机制。 待发栏满载时第三时间轴绝不阻塞，依配置执行 DISCARD_OLDEST 或
# CONVERT_AP。 配置由 config/domains/combat.json staging_bar 驱动。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## ActionCardStagingBar：Domain Logic Component
class_name ActionCardStagingBar
extends RefCounted

## StagingBarSnapshotDTO：待发栏快照数据传输模型
class StagingBarSnapshotDTO extends RefCounted:
	var owner_id: String = ""
	var max_capacity: int = 5
	var card_slots: Array[Dictionary] = []     # 已装载的待发行动卡 DTO 列表
	var is_full: bool = false
	var total_overflow_count: int = 0          # 历史满载溢出次数
	var accumulated_overflow_energy: int = 0   # 溢出转换能量/AP

	## 序列化待发栏快照为字典（卡牌 DTO 列表深拷贝）
	func to_dto() -> Dictionary:
		return {
			"owner_id": owner_id,
			"max_capacity": max_capacity,
			"card_slots": card_slots.duplicate(true),
			"is_full": is_full,
			"total_overflow_count": total_overflow_count,
			"accumulated_overflow_energy": accumulated_overflow_energy,
		}

var owner_id: String = ""
var max_capacity: int = 5
var cards: Array[PhysicalVerbRegistry.CombatActionCardEntity] = []
var total_overflow_count: int = 0
var accumulated_overflow_energy: int = 0

## 初始化待发栏：属主/容量（配置默认回退）/清空统计
func initialize(in_owner_id: String, capacity: int = -1) -> void:
	owner_id = in_owner_id
	if capacity > 0:
		max_capacity = capacity
	else:
		max_capacity = GameConfig.get_int("domains.combat", "staging_bar/max_capacity", 5)
	cards.clear()
	total_overflow_count = 0
	accumulated_overflow_energy = 0

## 将抽取到的卡牌推入待发栏（满载时执行配置策略，绝不阻塞时间轴流逝）
func enqueue_card(card: PhysicalVerbRegistry.CombatActionCardEntity) -> Dictionary:
	if card == null:
		return {"success": false, "reason": "NULL_CARD"}

	# 读取溢出处理策略并检查当前队列是否已达容量上限
	var overflow_policy := GameConfig.get_string("domains.combat", "staging_bar/overflow_policy", "DISCARD_OLDEST")
	var is_currently_full := cards.size() >= max_capacity

	# 满载时按配置策略执行挤出或折算 AP，保障时间轴推进不阻塞
	if is_currently_full:
		total_overflow_count += 1
		match overflow_policy:
			"DISCARD_OLDEST":
				var discarded: PhysicalVerbRegistry.CombatActionCardEntity = cards.pop_front() as PhysicalVerbRegistry.CombatActionCardEntity
				cards.append(card)
				return {
					"success": true,
					"action": "OVERFLOW_DISCARD_OLDEST",
					"discarded_card_id": discarded.card_id if discarded else "",
					"inserted_card_id": card.card_id
				}
			"CONVERT_AP":
				var bonus_action_points := GameConfig.get_int("domains.combat", "staging_bar/overflow_ap_bonus", 1)
				accumulated_overflow_energy += bonus_action_points
				return {
					"success": true,
					"action": "OVERFLOW_CONVERT_AP",
					"bonus_ap": bonus_action_points,
					"rejected_card_id": card.card_id
				}
			_:
				return {
					"success": false,
					"action": "OVERFLOW_REJECTED",
					"rejected_card_id": card.card_id
				}

	cards.append(card)
	return {"success": true, "action": "ENQUEUED", "card_id": card.card_id}

## 消耗/打出手牌
func pop_card(card_id: String) -> PhysicalVerbRegistry.CombatActionCardEntity:
	for card_index in range(cards.size()):
		if cards[card_index].card_id == card_id:
			var card := cards[card_index]
			cards.remove_at(card_index)
			return card
	return null

## 待发栏快照（容量/满载/溢出统计/卡牌列表）
func get_snapshot() -> StagingBarSnapshotDTO:
	var snapshot := StagingBarSnapshotDTO.new()
	snapshot.owner_id = owner_id
	snapshot.max_capacity = max_capacity
	snapshot.is_full = (cards.size() >= max_capacity)
	snapshot.total_overflow_count = total_overflow_count
	snapshot.accumulated_overflow_energy = accumulated_overflow_energy
	for card in cards:
		snapshot.card_slots.append(card.to_dto())
	return snapshot
