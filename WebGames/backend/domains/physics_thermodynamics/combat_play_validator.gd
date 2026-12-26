# ==============================================================================
# 模块归属: 业务领域层 (Domains · 核心战斗与魔法集群 (Combat & Magic))
# 文件路径: res://backend/domains/physics_thermodynamics/combat_play_validator.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: GameConfig, EventBusCore | 配置:
# config/domains/combat.json | 信号: EventBus 领域广播
# 职责说明: 回合抽卡卡牌打出制的出牌前置校验——**手牌持有 + AP 势能轴**双条件。 AP > 0  先攻主动态：可消耗 ap_cost 打出任意手牌； AP < 0  硬直受制态：
# 禁止主动打出消耗 AP 的攻击/魔法卡，仅可打出 被动招架类防御卡（PARRY/BLOCK/INTER，verb 或效果层声明）； AP = 0  均势态：允许（先手判定由
# CombatPipelineFSM 逻辑处理）。 区间与防御动词集由 config/domains/combat.json ap_axis/guard_verbs 驱动。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## CombatPlayValidator：Domain Logic Component
class_name CombatPlayValidator
extends RefCounted

## 出牌校验：hand 为持有手牌（Array[CombatActionCardEntity] 或 id 数组均可），
## current_ap 为参与者当前势能；返回受控失败码或放行。
static func validate_play(
	card: PhysicalVerbRegistry.CombatActionCardEntity,
	held_cards: Array,
	current_action_points: int
) -> Dictionary:
	if card == null or card.card_id.is_empty():
		return {"success": false, "error_code": "CARD_NOT_DEFINED"}
	if not _hand_contains(held_cards, card.card_id):
		return {"success": false, "error_code": "HAND_NOT_CONTAIN", "card_id": card.card_id}

	var stagger_min := GameConfig.get_int("domains.combat", "ap_axis/stagger_min", -10)
	var guard_verbs: Array = GameConfig.get_array("domains.combat", "guard_verbs", ["PARRY", "BLOCK", "INTER"])
	if current_action_points < 0:
		if current_action_points < stagger_min:
			return {"success": false, "error_code": "AP_OVERFLOW_BELOW_STAGGER", "ap": current_action_points}
		if not _is_guard_card(card, guard_verbs):
			return {
				"success": false,
				"error_code": "AP_INSUFFICIENT_OR_STAGGERED",
				"ap": current_action_points,
				"card_id": card.card_id,
			}
	return {"success": true, "card_id": card.card_id, "ap": current_action_points}

## 防御类放行判定：物理防御动词 或 效果层声明 guard/defense 的卡
static func _is_guard_card(card: PhysicalVerbRegistry.CombatActionCardEntity, guard_verbs: Array) -> bool:
	if guard_verbs.has(card.verb_type):
		return true
	for effect in card.effects:
		if effect is Dictionary:
			var kind := str(effect.get("kind", ""))
			if kind == "guard" or kind == "defense":
				return true
	return false

## 检查目标卡牌 ID 是否存在于当前持有手牌集合中
static func _hand_contains(held_cards: Array, card_id: String) -> bool:
	for card_entry in held_cards:
		if card_entry is PhysicalVerbRegistry.CombatActionCardEntity:
			if card_entry.card_id == card_id:
				return true
		elif str(card_entry) == card_id:
			return true
	return false
