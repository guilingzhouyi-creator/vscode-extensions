# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/dto/runtime_session_state.gd
# 架构定位: Domain Runtime State Container
# 依赖与触发: 上游: WorldSessionRuntimeService | 下游: WorldGatewayModel
# 配置与信号: 无直接信号，由 WorldSessionRuntimeService 编排
# 职责说明: 集中承载当前活跃世界会话的状态数据容器与快照序列化能力。
# 退出语义与设计依据: 卡拉尔领域第一性原理 (Inv-SESSION-VAULT-3)
# ==============================================================================

## RuntimeSessionState：后端常驻会话运行时快照容器
class_name RuntimeSessionState
extends RefCounted

var account_id: String = ""
var is_authenticated: bool = false
var session_token_hash: String = ""
var gateway_fsm: Variant = null
var active_mods: Array = []
var adapted_mod_manifest: Dictionary = {}
var narrative_dag_session: RefCounted = null
var world_id: String = ""
var slot_id: String = ""
var character_id: String = ""
var character_name: String = ""
var race_id: String = ""
var current_location_id: String = ""
var game_mode: int = WorldGatewayModel.GameMode.SINGLE_PLAYER
var level: int = 1
var hp_current: float = 100.0
var hp_max: float = 100.0
var mp_current: float = 50.0
var mp_max: float = 50.0
var ap_current: float = 10.0
var ap_max: float = 10.0
var wallet_gold: int = 0
var wallet_mana_monocrystals: int = 0
var ledger_nonce: int = 0
var attribute_values: Dictionary = {}
var attribute_levels: Dictionary = {}
var unallocated_potential_points: int = 0
var title_rank_key: String = ""
var calendar_years: int = 1
var calendar_months: int = 1
var calendar_days: int = 1
var travel_hours: int = 0
var mana_density_tier: int = 1
var unread_mail_count: int = 0
var gacha_pity_counter: int = 0
var guild_faction_id: String = ""
var ops_bulletin_brief: Dictionary = {}
var active_red_dot_paths: Array[String] = []
var quest_tracker: Variant = null
var world_instance: Variant = null
var character_profile: Variant = null
var prologue_context: Variant = null
var wearable_inventory: WearableInventoryAggregate = null
var physiology_sheet: CharacterPhysiologySheet = null
var extra_providers: Dictionary = {}
var registered_provider_keys: Array[String] = []
var world_active: bool = false
var in_combat: bool = false
var in_cutscene: bool = false
var is_dead: bool = false
var is_paused: bool = false
var hud_dirty: bool = false
var world_dirty: bool = false
var last_hud_sync_ms: int = 0
var last_agent_action_ms: int = 0

## 重置当前世界实例与运行时 HUD 关联字段
func reset_world_fields() -> void:
	# 1. 清空世界与角色基础标识及模式状态
	world_id = ""
	slot_id = ""
	character_id = ""
	character_name = ""
	race_id = ""
	current_location_id = ""
	game_mode = WorldGatewayModel.GameMode.UNSELECTED
	active_mods.clear()
	adapted_mod_manifest.clear()
	narrative_dag_session = null
	# 2. 复位生理池、经济账本、属性、历法与运行标志
	level = 1
	hp_current = 100.0
	hp_max = 100.0
	mp_current = 50.0
	mp_max = 50.0
	ap_current = 10.0
	ap_max = 10.0
	wallet_gold = 0
	wallet_mana_monocrystals = 0
	ledger_nonce = 0
	attribute_values.clear()
	attribute_levels.clear()
	unallocated_potential_points = 0
	title_rank_key = ""
	calendar_years = 1
	calendar_months = 1
	calendar_days = 1
	travel_hours = 0
	mana_density_tier = 1
	unread_mail_count = 0
	gacha_pity_counter = 0
	guild_faction_id = ""
	ops_bulletin_brief.clear()
	active_red_dot_paths.clear()
	quest_tracker = null
	world_instance = null
	character_profile = null
	prologue_context = null
	wearable_inventory = null
	physiology_sheet = null
	extra_providers.clear()
	registered_provider_keys.clear()
	world_active = false
	in_combat = false
	in_cutscene = false
	is_dead = false
	is_paused = false
	hud_dirty = false
	world_dirty = false
	last_hud_sync_ms = 0
	last_agent_action_ms = 0

## 重置账号会话与当前世界运行时状态
func reset_all() -> void:
	account_id = ""
	is_authenticated = false
	session_token_hash = ""
	gateway_fsm = null
	reset_world_fields()

## 导出用于多域存盘的会话状态快照
func to_save_snapshot() -> Dictionary:
	# 组装账号、世界、角色、属性与历法持久化快照字典
	return {
		"account_id": account_id,
		"world_id": world_id,
		"slot_id": slot_id,
		"character_id": character_id,
		"character_name": character_name,
		"race_id": race_id,
		"current_location_id": current_location_id,
		"game_mode": game_mode,
		"level": level,
		"hp_current": hp_current,
		"hp_max": hp_max,
		"mp_current": mp_current,
		"mp_max": mp_max,
		"ap_current": ap_current,
		"ap_max": ap_max,
		"wallet_gold": wallet_gold,
		"wallet_mana_monocrystals": wallet_mana_monocrystals,
		"unallocated_potential_points": unallocated_potential_points,
		"title_rank_key": title_rank_key,
		"unread_mail_count": unread_mail_count,
		"gacha_pity_counter": gacha_pity_counter,
		"guild_faction_id": guild_faction_id,
		"attribute_values": attribute_values.duplicate(),
		"attribute_levels": attribute_levels.duplicate(),
		"calendar": {
			"years": calendar_years,
			"months": calendar_months,
			"days": calendar_days,
			"travel_hours": travel_hours
		}
	}

## 将多域存盘快照字典回填至当前运行时会话容器
func apply_save_snapshot(snapshot: Dictionary) -> void:
	if snapshot.is_empty():
		return
	if not String(snapshot.get("account_id", "")).is_empty():
		account_id = String(snapshot.get("account_id", account_id))
	if not String(snapshot.get("world_id", "")).is_empty():
		world_id = String(snapshot.get("world_id", world_id))
	if not String(snapshot.get("slot_id", "")).is_empty():
		slot_id = String(snapshot.get("slot_id", slot_id))
	if not String(snapshot.get("character_id", "")).is_empty():
		character_id = String(snapshot.get("character_id", character_id))
	if not String(snapshot.get("character_name", "")).is_empty():
		character_name = String(snapshot.get("character_name", character_name))
	race_id = String(snapshot.get("race_id", race_id))
	current_location_id = String(snapshot.get("current_location_id", current_location_id))
	game_mode = int(snapshot.get("game_mode", game_mode))
	level = maxi(1, int(snapshot.get("level", level)))
	hp_max = maxf(1.0, float(snapshot.get("hp_max", hp_max)))
	hp_current = clampf(float(snapshot.get("hp_current", hp_current)), 0.0, hp_max)
	mp_max = maxf(1.0, float(snapshot.get("mp_max", mp_max)))
	mp_current = clampf(float(snapshot.get("mp_current", mp_current)), 0.0, mp_max)
	ap_max = maxf(1.0, float(snapshot.get("ap_max", ap_max)))
	ap_current = clampf(float(snapshot.get("ap_current", ap_current)), 0.0, ap_max)
	wallet_gold = maxi(0, int(snapshot.get("wallet_gold", wallet_gold)))
	wallet_mana_monocrystals = maxi(0, int(snapshot.get("wallet_mana_monocrystals", wallet_mana_monocrystals)))
	unallocated_potential_points = maxi(0, int(snapshot.get("unallocated_potential_points", unallocated_potential_points)))
	title_rank_key = String(snapshot.get("title_rank_key", title_rank_key))
	unread_mail_count = maxi(0, int(snapshot.get("unread_mail_count", unread_mail_count)))
	gacha_pity_counter = maxi(0, int(snapshot.get("gacha_pity_counter", gacha_pity_counter)))
	guild_faction_id = String(snapshot.get("guild_faction_id", guild_faction_id))
	var saved_attrs: Variant = snapshot.get("attribute_values", null)
	if saved_attrs is Dictionary:
		attribute_values = (saved_attrs as Dictionary).duplicate(true)
	var saved_levels: Variant = snapshot.get("attribute_levels", null)
	if saved_levels is Dictionary:
		attribute_levels = (saved_levels as Dictionary).duplicate(true)
	var saved_calendar: Variant = snapshot.get("calendar", null)
	if saved_calendar is Dictionary:
		var calendar_payload := saved_calendar as Dictionary
		calendar_years = maxi(1, int(calendar_payload.get("years", calendar_years)))
		calendar_months = clampi(int(calendar_payload.get("months", calendar_months)), 1, 12)
		calendar_days = clampi(int(calendar_payload.get("days", calendar_days)), 1, 30)
		travel_hours = clampi(int(calendar_payload.get("travel_hours", travel_hours)), 0, 23)
