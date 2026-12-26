# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/quest_causality/faction_bounty_and_causality_fsm.gd
# 架构定位: Domain FSM / Lifecycle Session Engine
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: inventory | 配置: config/domains/quest.json
# | 信号: EventBus 领域广播
# 职责说明: 任务结算阵营声望奖惩、恶名通缉诛杀令跃迁。 通缉阈值与叙事文案由 config/quest.json、config/narratives/quest.json 驱动。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## FactionBountyAndCausalityFSM：Domain FSM / Lifecycle Session Engine
class_name FactionBountyAndCausalityFSM extends RefCounted

## 任务结算：阵营声望奖惩叠加 → 恶名通缉阈值判定并广播（诛杀令跃迁）
static func apply_quest_settlement(
	character_id: String,
	quest: QuestCausalityAggregate,
	reputation_map: Dictionary
) -> Dictionary:
	var bounty_threshold := GameConfig.get_int("domains.quest", "bounty/trigger_threshold", -50)
	var is_bounty_triggered := false
	for faction in quest.faction_reputation_rewards:
		var delta: Variant = int(quest.faction_reputation_rewards[faction])
		var current: Variant = reputation_map.get(faction, 0) + delta
		reputation_map[faction] = current

		# 恶名通缉判定: 阵营声望跌破阈值
		if current <= bounty_threshold:
			is_bounty_triggered = true
			EventBusCore.get_instance().emit_narrative_by_key(
				"quest/bounty_triggered", "bounty", [character_id, faction, current]
			)

	EventBusCore.get_instance().emit_narrative_by_key(
		"quest/quest_settled", "quest", [quest.quest_title, character_id, quest.gold_reward]
	)

	return { "reputations": reputation_map, "bounty_triggered": is_bounty_triggered }
