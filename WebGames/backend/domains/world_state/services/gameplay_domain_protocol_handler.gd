# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/services/gameplay_domain_protocol_handler.gd
# 架构定位: Domain Protocol Action Handler / Core Gameplay Domains
# 依赖与触发: 上游: UnifiedProtocolDispatcher | 下游: WorldSessionRuntimeService, WorldBossAggregate,
# GachaProbabilitySolver, EquipmentEnhancementSolver, MapAndEcologySolver
# 职责说明: 承接 combat/economy/gacha/quest/crafting/grimoire/monster_ecology/world_navigation
# 统一协议动作并同步运行时会话状态。
# 退出语义与设计依据: 统一协议全域路由与权威会话状态同步契约 (Inv-FE-BE-CONTRACT-1)
# ==============================================================================

## GameplayDomainProtocolHandler：核心玩法域统一协议分发处理器
class_name GameplayDomainProtocolHandler
extends RefCounted

const DEFAULT_HEALTH_MAX: float = 1000.0
const DEFAULT_ACTION_COST: float = 2.0
const DEFAULT_SKILL_POWER: float = 250.0
const DEFAULT_SELL_RATIO: float = 0.70
const DEFAULT_GACHA_PRICE: int = 160
const DEFAULT_BOSS_CODE: String = "BOSS_ENCOUNTER_01"
const DEFAULT_BOSS_STAGES: int = 3
const DEFAULT_BOSS_STAGE_HEALTH: float = 10000.0

static var _boss_encounters: Dictionary = {}
static var _quest_records: Dictionary = {}
static var _faction_reputations: Dictionary = {}
static var _authored_books: Array = []
static var _gacha_pity_counter: int = 0
static var _combat_config_version: int = -1
static var _cached_default_hp: float = DEFAULT_HEALTH_MAX
static var _cached_default_ap_cost: float = DEFAULT_ACTION_COST
static var _cached_base_skill_damage: float = DEFAULT_SKILL_POWER
static var _cached_sell_back_ratio: float = DEFAULT_SELL_RATIO
static var _cached_gacha_pull_cost: int = DEFAULT_GACHA_PRICE

## 按配置重载版本号同步战斗、商店回收率与抽卡消费参数缓存
static func _sync_gameplay_config_cache() -> void:
	var current_version := GameConfig.config_reload_version()
	if _combat_config_version == current_version:
		return
	_cached_default_hp = GameConfig.get_float(GameConfigTables.DOMAINS_COMBAT, "player_defaults/hp_max", DEFAULT_HEALTH_MAX)
	_cached_default_ap_cost = float(abs(GameConfig.get_int(GameConfigTables.DOMAINS_COMBAT, "card_defaults/ap_cost", -int(DEFAULT_ACTION_COST))))
	_cached_base_skill_damage = GameConfig.get_float(GameConfigTables.DOMAINS_COMBAT, "damage_defaults/base_skill_damage", DEFAULT_SKILL_POWER)
	_cached_sell_back_ratio = clampf(GameConfig.get_float(GameConfigTables.DOMAINS_ECONOMY, "shop/sell_back_ratio", DEFAULT_SELL_RATIO), 0.05, 1.0)
	_cached_gacha_pull_cost = maxi(1, GameConfig.get_int(GameConfigTables.DOMAINS_GACHA, "banner_defaults/cost_per_pull_gold", DEFAULT_GACHA_PRICE))
	_combat_config_version = current_version

## 分发核心玩法领域客户端协议动作并返回统一响应包
static func dispatch(request: ClientRequestEnvelopeDTO) -> UnifiedResponseEnvelopeDTO:
	var payload_map: Dictionary = request.payload if request.payload is Dictionary else {}
	match request.domain:
		"combat":
			return _handle_combat(request.request_id, request.action_type, payload_map)
		"economy":
			return _handle_economy(request.request_id, request.action_type, payload_map)
		"gacha":
			return _handle_gacha(request.request_id, request.action_type, payload_map)
		"quest":
			return _handle_quest(request.request_id, request.action_type, payload_map)
		"crafting":
			return _handle_crafting(request.request_id, request.action_type, payload_map)
		"grimoire":
			return _handle_grimoire(request.request_id, request.action_type, payload_map)
		"monster_ecology":
			return _handle_ecology(request.request_id, request.action_type, payload_map)
		"world_navigation":
			return _handle_navigation(request.request_id, request.action_type, payload_map)
	return UnifiedProtocolFactory.create_unhandled_action_response(request.request_id, request.action_type)

## 获取或按默认配置初始化指定标识的世界首领遭遇聚合实体
static func _resolve_boss(battle_identifier: String) -> WorldBossAggregate:
	var clean_key := battle_identifier.strip_edges()
	if clean_key.is_empty():
		clean_key = GameConfig.get_string(GameConfigTables.DOMAINS_WORLD_BOSS, "entity_defaults/boss_uid", DEFAULT_BOSS_CODE)
	if _boss_encounters.has(clean_key):
		return _boss_encounters[clean_key] as WorldBossAggregate
	var boss_entity := WorldBossAggregate.new()
	boss_entity.boss_uid = clean_key
	boss_entity.total_phases = maxi(1, GameConfig.get_int(GameConfigTables.DOMAINS_WORLD_BOSS, "entity_defaults/total_phases", DEFAULT_BOSS_STAGES))
	boss_entity.current_phase_index = maxi(1, GameConfig.get_int(GameConfigTables.DOMAINS_WORLD_BOSS, "entity_defaults/current_phase_index", 1))
	boss_entity.phase_max_hp = maxf(1.0, GameConfig.get_float(GameConfigTables.DOMAINS_WORLD_BOSS, "entity_defaults/phase_max_hp", DEFAULT_BOSS_STAGE_HEALTH))
	boss_entity.phase_current_hp = maxf(0.0, GameConfig.get_float(GameConfigTables.DOMAINS_WORLD_BOSS, "entity_defaults/phase_current_hp", boss_entity.phase_max_hp))
	boss_entity.mechanism_shield_hp = maxf(0.0, GameConfig.get_float(GameConfigTables.DOMAINS_WORLD_BOSS, "entity_defaults/mechanism_shield_hp", 0.0))
	_boss_encounters[clean_key] = boss_entity
	return boss_entity

## 处理战斗域快照拉取与技能施放动作
static func _handle_combat(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	# 1. 同步配置缓存并定位当前首领遭遇实体
	_sync_gameplay_config_cache()
	var boss_entity := _resolve_boss(str(payload_map.get("target_id", "")))
	var has_active_world := WorldSessionRuntimeService.has_active_world()
	# 2. 响应战斗实时快照查询请求
	if action_type == "GET_COMBAT_SNAPSHOT":
		var default_health := _cached_default_hp
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {
			"battle_id": boss_entity.boss_uid,
			"boss_uid": boss_entity.boss_uid,
			"current_phase": boss_entity.current_phase_index,
			"total_phases": boss_entity.total_phases,
			"boss_hp": boss_entity.phase_current_hp,
			"boss_max_hp": boss_entity.phase_max_hp,
			"shield_hp": boss_entity.mechanism_shield_hp,
			"defeated": boss_entity.is_defeated,
			"player_hp": WorldSessionRuntimeService.get_hp_current() if has_active_world else default_health,
			"player_max_hp": WorldSessionRuntimeService.get_hp_max() if has_active_world else default_health,
			"player_mp": WorldSessionRuntimeService.get_mp_current() if has_active_world else 50.0,
			"player_ap": WorldSessionRuntimeService.get_ap_current() if has_active_world else 10.0,
		}, "protocol.gameplay.combat_snapshot_ok")
	# 3. 处理技能施放：扣除消耗、结算首领阶段伤害并返回战果
	if action_type == "CAST_SKILL":
		var skill_identifier := str(payload_map.get("skill_id", "")).strip_edges()
		var default_ap_cost := _cached_default_ap_cost
		var action_point_cost := maxf(0.0, float(payload_map.get("ap_cost", default_ap_cost)))
		var base_damage := float(payload_map.get("base_damage", _cached_base_skill_damage))
		var mana_point_cost := maxf(0.0, float(payload_map.get("mp_cost", maxf(5.0, default_ap_cost * 2.5))))
		var damage_multiplier := clampf(float(payload_map.get("skill_multiplier", 1.0)), 0.1, 10.0)
		if has_active_world:
			WorldSessionRuntimeService.apply_mutation_and_sync({"ap_delta": - action_point_cost, "mp_delta": - mana_point_cost, "cause": skill_identifier}, -1, false)
		var damage_outcome := ConfigurablePhaseTransitionFSM.apply_boss_damage(boss_entity, "PLAYER", base_damage * damage_multiplier)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {
			"skill_id": skill_identifier,
			"target_id": boss_entity.boss_uid,
			"actual_damage": float(damage_outcome.get("actual_damage", 0.0)),
			"phase_current_hp": float(damage_outcome.get("phase_current_hp", boss_entity.phase_current_hp)),
			"boss_hp": boss_entity.phase_current_hp,
			"current_phase": boss_entity.current_phase_index,
			"defeated": boss_entity.is_defeated,
		}, "protocol.gameplay.cast_skill_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理商店买卖、拍卖行交易与货币兑换动作
static func _handle_economy(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	# 1. 读取经济配置与当前活跃钱包余额
	_sync_gameplay_config_cache()
	var has_active_world := WorldSessionRuntimeService.has_active_world()
	var current_gold := WorldSessionRuntimeService.get_wallet_gold() if has_active_world else int(payload_map.get("wallet_gold", 0))
	# 2. 处理购买与拍卖竞拍扣款
	if action_type == "SHOP_BUY" or action_type == "AUCTION_BUYOUT" or action_type == "AUCTION_BID":
		var unit_price := maxi(0, int(payload_map.get("unit_price", 0)))
		var purchase_count := maxi(1, int(payload_map.get("quantity", 1)))
		var total_cost := unit_price * purchase_count
		if has_active_world and current_gold < total_cost:
			return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_INSUFFICIENT_GOLD, {}, {"wallet_gold": current_gold})
		var updated_gold := current_gold - total_cost
		if has_active_world:
			var snapshot_after := WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": - total_cost, "reason": action_type}, -1, false)
			updated_gold = snapshot_after.wallet_gold
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"wallet_gold": updated_gold, "delta_gold": - total_cost}, "protocol.gameplay.economy_buy_ok")
	# 3. 处理商店出售回款与货币双向兑换
	if action_type == "SHOP_SELL":
		var unit_price := maxi(0, int(payload_map.get("unit_price", 0)))
		var sell_count := maxi(1, int(payload_map.get("quantity", 1)))
		var payout_gold := int(round(float(unit_price * sell_count) * _cached_sell_back_ratio))
		var updated_gold := current_gold + payout_gold
		if has_active_world:
			var snapshot_after := WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": payout_gold, "reason": "SHOP_SELL"}, -1, false)
			updated_gold = snapshot_after.wallet_gold
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"wallet_gold": updated_gold, "delta_gold": payout_gold}, "protocol.gameplay.economy_sell_ok")
	if action_type == "EXCHANGE_CURRENCY":
		var delta_gold := int(payload_map.get("delta_gold", 0))
		var delta_crystals := int(payload_map.get("delta_crystals", 0))
		if has_active_world:
			var snapshot_after := WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": delta_gold, "wallet_mana_monocrystals_delta": delta_crystals, "reason": "EXCHANGE_CURRENCY"}, -1, false)
			return UnifiedProtocolFactory.create_ok_with_key(request_id, {"wallet_gold": snapshot_after.wallet_gold, "wallet_mana_monocrystals": snapshot_after.wallet_mana_monocrystals}, "protocol.gameplay.currency_exchange_ok")
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"wallet_gold": maxi(0, current_gold + delta_gold)}, "protocol.gameplay.currency_exchange_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理抽卡祈愿扣费、真实保底累积推进与五星概率判定动作
static func _handle_gacha(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	_sync_gameplay_config_cache()
	if action_type == "PULL_GACHA":
		var pull_count := maxi(1, int(payload_map.get("pull_count", 1)))
		var total_cost := _cached_gacha_pull_cost * pull_count
		var has_active_world := WorldSessionRuntimeService.has_active_world()
		var current_gold := WorldSessionRuntimeService.get_wallet_gold() if has_active_world else total_cost
		if has_active_world and current_gold < total_cost:
			return UnifiedProtocolFactory.create_error_from_code(request_id, BackendErrorCodes.ERR_INSUFFICIENT_CURRENCY, {}, {"wallet_gold": current_gold})
		if has_active_world:
			WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": - total_cost, "reason": "PULL_GACHA"}, -1, false)
		var rng := DeterministicRNG.global()
		var hit_five_star := false
		var last_rate := GachaProbabilitySolver.calculate_current_5star_rate(_gacha_pity_counter + 1)
		for pull_step in range(pull_count):
			_gacha_pity_counter += 1
			last_rate = GachaProbabilitySolver.calculate_current_5star_rate(_gacha_pity_counter)
			if rng.randf() < last_rate:
				hit_five_star = true
				_gacha_pity_counter = 0
		WorldSessionRuntimeService.set_gacha_pity_counter(_gacha_pity_counter)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {
			"pull_count": pull_count,
			"spent": total_cost,
			"rate_5star": last_rate,
			"hit_5star": hit_five_star,
			"pity_counter": _gacha_pity_counter
		}, "protocol.gameplay.gacha_pull_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理悬赏任务接取、状态流转（含追踪器联动、金币奖励与阵营声望结算）与列表查询动作
static func _handle_quest(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	var quest_identifier := str(payload_map.get("quest_id", "")).strip_edges()
	if action_type == "ACCEPT_BOUNTY" or action_type == "TRANSITION_QUEST":
		var target_status := str(payload_map.get("next_status", "ACTIVE"))
		var previous_status := str(_quest_records.get(quest_identifier, ""))
		if not quest_identifier.is_empty():
			_quest_records[quest_identifier] = target_status
			WorldSessionRuntimeService.update_quest_tracker_state(
				quest_identifier, target_status, int(payload_map.get("current_count", 0)), int(payload_map.get("target_count", 1))
			)
		var gold_reward := maxi(0, int(payload_map.get("gold_reward", 0)))
		var is_settlement_transition: bool = (target_status == "COMPLETED" or target_status == "CLAIMED") and previous_status != target_status
		if is_settlement_transition:
			if gold_reward > 0 and WorldSessionRuntimeService.has_active_world():
				WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": gold_reward, "reason": "QUEST_SETTLED"}, -1, false)
			var reputation_rewards: Variant = payload_map.get("faction_reputation_rewards", {})
			if reputation_rewards is Dictionary and not (reputation_rewards as Dictionary).is_empty():
				var quest_aggregate := QuestCausalityAggregate.new()
				quest_aggregate.quest_title = quest_identifier
				quest_aggregate.gold_reward = gold_reward
				quest_aggregate.faction_reputation_rewards = (reputation_rewards as Dictionary).duplicate()
				FactionBountyAndCausalityFSM.apply_quest_settlement(WorldSessionRuntimeService.get_active_character_id(), quest_aggregate, _faction_reputations)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {
			"quest_id": quest_identifier,
			"status": target_status,
			"reputations": _faction_reputations.duplicate()
		}, "protocol.gameplay.quest_update_ok")
	if action_type == "GET_QUESTS":
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"quest_states": _quest_records.duplicate(), "reputations": _faction_reputations.duplicate()}, "protocol.gameplay.quest_list_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理配方锻造、装备强化与装备拆解返还动作
static func _handle_crafting(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	_sync_gameplay_config_cache()
	if action_type == "CRAFT_RECIPE" or action_type == "ENHANCE_EQUIPMENT":
		var target_level := maxi(0, int(payload_map.get("target_level", 1)))
		var enhance_cost := EquipmentEnhancementSolver.calculate_enhance_cost(maxi(0, target_level - 1))
		var gold_cost := int(enhance_cost.get("gold_cost", 0))
		if WorldSessionRuntimeService.has_active_world() and gold_cost > 0:
			WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": - gold_cost, "reason": action_type}, -1, false)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"action": action_type, "gold_cost": gold_cost, "crystal_cost": int(enhance_cost.get("crystal_cost", 0))}, "protocol.gameplay.crafting_ok")
	if action_type == "DISMANTLE_ITEM":
		var refund_gold := _resolve_dismantle_refund_gold(payload_map)
		if WorldSessionRuntimeService.has_active_world():
			WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": refund_gold, "reason": "DISMANTLE_ITEM"}, -1, false)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"refund_gold": refund_gold}, "protocol.gameplay.dismantle_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 从 items.core 配置与卖出回收率推导拆解返还金币，缺失时安全回退请求值或默认最小值
static func _resolve_dismantle_refund_gold(payload_map: Dictionary) -> int:
	if payload_map.has("refund_gold"):
		return maxi(1, int(payload_map.get("refund_gold", 10)))
	var canonical_id := str(payload_map.get("canonical_id", payload_map.get("item_id", ""))).strip_edges()
	if not canonical_id.is_empty():
		var item_def := GameConfig.get_dict("items.core", "items/" + canonical_id, {})
		var base_price := int(item_def.get("base_value_gold", item_def.get("value_gold", 0)))
		if base_price > 0:
			return maxi(1, int(round(float(base_price) * _cached_sell_back_ratio)))
	return 25

## 处理魔导书发布、学习、语法树编译与版税领取动作
static func _handle_grimoire(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if action_type == "PUBLISH_GRIMOIRE" or action_type == "LEARN_GRIMOIRE" or action_type == "COMPILE_AST":
		var book_identifier := str(payload_map.get("book_id", "GRIM_CUSTOM"))
		_authored_books.append({"book_id": book_identifier, "action": action_type})
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"book_id": book_identifier, "authored_count": _authored_books.size()}, "protocol.gameplay.grimoire_ok")
	if action_type == "CLAIM_ROYALTIES":
		var claim_amount := maxi(0, int(payload_map.get("amount", 0)))
		if WorldSessionRuntimeService.has_active_world() and claim_amount > 0:
			WorldSessionRuntimeService.apply_mutation_and_sync({"wallet_gold_delta": claim_amount, "reason": "CLAIM_ROYALTIES"}, -1, false)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"claimed_gold": claim_amount}, "protocol.gameplay.royalties_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理魔物生态兽潮风险评估动作（缺省魔素浓度从当前活跃历法环境层推导）
static func _handle_ecology(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if action_type == GameplaySocialProtocol.ACTION_EVALUATE_ECOLOGY:
		var mana_density := 1.2
		if payload_map.has("mana_density"):
			mana_density = float(payload_map.get("mana_density", 1.2))
		elif WorldSessionRuntimeService.has_active_world():
			var live_snapshot := WorldSessionRuntimeService.pull_authoritative_hud_snapshot()
			if live_snapshot.calendar_env != null:
				mana_density = float(live_snapshot.calendar_env.mana_density_tier)
		var risk_score := MapAndEcologySolver.evaluate_beast_swarm_risk(mana_density, float(payload_map.get("public_order", 80.0)))
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"action": action_type, "swarm_risk": risk_score, "mana_density": mana_density}, "protocol.gameplay.ecology_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 处理大地图行军时钟推演动作
static func _handle_navigation(request_id: String, action_type: String, payload_map: Dictionary) -> UnifiedResponseEnvelopeDTO:
	if action_type == GameplaySocialProtocol.ACTION_ADVANCE_MARCH:
		var hours := maxi(1, int(payload_map.get("hours", 1)))
		if WorldSessionRuntimeService.has_active_world():
			WorldSessionRuntimeService.apply_mutation_and_sync({"clock_hours_delta": hours}, -1, false)
		return UnifiedProtocolFactory.create_ok_with_key(request_id, {"action": action_type, "hours": hours}, "protocol.gameplay.navigation_ok")
	return UnifiedProtocolFactory.create_unhandled_action_response(request_id, action_type)

## 将单个世界首领遭遇聚合序列化为纯值快照字典
static func _serialize_boss_encounter(boss_entity: WorldBossAggregate) -> Dictionary:
	return {
		"boss_uid": boss_entity.boss_uid,
		"boss_title": boss_entity.boss_title,
		"total_phases": boss_entity.total_phases,
		"current_phase_index": boss_entity.current_phase_index,
		"phase_max_hp": boss_entity.phase_max_hp,
		"phase_current_hp": boss_entity.phase_current_hp,
		"mechanism_shield_hp": boss_entity.mechanism_shield_hp,
		"is_invulnerable": boss_entity.is_invulnerable,
		"is_channeling_wipe_spell": boss_entity.is_channeling_wipe_spell,
		"is_defeated": boss_entity.is_defeated
	}

## 依据快照字典重建世界首领遭遇聚合实例
static func _deserialize_boss_encounter(boss_key: String, raw_boss: Dictionary) -> WorldBossAggregate:
	var boss_entity := WorldBossAggregate.new()
	boss_entity.boss_uid = String(raw_boss.get("boss_uid", boss_key))
	boss_entity.boss_title = String(raw_boss.get("boss_title", boss_entity.boss_title))
	boss_entity.total_phases = maxi(1, int(raw_boss.get("total_phases", boss_entity.total_phases)))
	boss_entity.current_phase_index = maxi(1, int(raw_boss.get("current_phase_index", boss_entity.current_phase_index)))
	boss_entity.phase_max_hp = maxf(1.0, float(raw_boss.get("phase_max_hp", boss_entity.phase_max_hp)))
	boss_entity.phase_current_hp = maxf(0.0, float(raw_boss.get("phase_current_hp", boss_entity.phase_current_hp)))
	boss_entity.mechanism_shield_hp = maxf(0.0, float(raw_boss.get("mechanism_shield_hp", boss_entity.mechanism_shield_hp)))
	boss_entity.is_invulnerable = bool(raw_boss.get("is_invulnerable", false))
	boss_entity.is_channeling_wipe_spell = bool(raw_boss.get("is_channeling_wipe_spell", false))
	boss_entity.is_defeated = bool(raw_boss.get("is_defeated", false))
	return boss_entity

## 导出核心玩法域运行时状态快照（首领遭遇、悬赏进度与已着魔导书）供世界存档持久化
static func export_runtime_domain_state() -> Dictionary:
	var boss_snapshots: Dictionary = {}
	for boss_key in _boss_encounters.keys():
		var boss_entity: WorldBossAggregate = _boss_encounters[boss_key] as WorldBossAggregate
		if boss_entity != null:
			boss_snapshots[String(boss_key)] = _serialize_boss_encounter(boss_entity)
	return {
		"boss_encounters": boss_snapshots,
		"quest_records": _quest_records.duplicate(true),
		"faction_reputations": _faction_reputations.duplicate(true),
		"authored_books": _authored_books.duplicate(true),
		"gacha_pity_counter": _gacha_pity_counter
	}

## 从世界存档快照恢复核心玩法域运行时状态
static func restore_runtime_domain_state(snapshot: Dictionary) -> void:
	clear_runtime_state()
	var saved_quests: Variant = snapshot.get("quest_records", null)
	if saved_quests is Dictionary:
		_quest_records = (saved_quests as Dictionary).duplicate(true)
	var saved_reputations: Variant = snapshot.get("faction_reputations", null)
	if saved_reputations is Dictionary:
		_faction_reputations = (saved_reputations as Dictionary).duplicate(true)
	_gacha_pity_counter = maxi(0, int(snapshot.get("gacha_pity_counter", 0)))
	WorldSessionRuntimeService.set_gacha_pity_counter(_gacha_pity_counter)
	var saved_books: Variant = snapshot.get("authored_books", null)
	if saved_books is Array:
		_authored_books = (saved_books as Array).duplicate(true)
	var saved_bosses: Variant = snapshot.get("boss_encounters", null)
	if saved_bosses is Dictionary:
		for boss_key in (saved_bosses as Dictionary).keys():
			var raw_boss: Variant = (saved_bosses as Dictionary)[boss_key]
			if raw_boss is Dictionary:
				_boss_encounters[String(boss_key)] = _deserialize_boss_encounter(String(boss_key), raw_boss as Dictionary)

## 清空核心玩法域进程级运行时缓存（供退出世界与测试隔离复用）
static func clear_runtime_state() -> void:
	_boss_encounters.clear()
	_quest_records.clear()
	_faction_reputations.clear()
	_authored_books.clear()
	_gacha_pity_counter = 0
	_combat_config_version = -1
