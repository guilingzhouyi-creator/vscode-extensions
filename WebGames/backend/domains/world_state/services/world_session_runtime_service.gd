# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/services/world_session_runtime_service.gd
# 架构定位: Domain Runtime State Service / Session & HUD Resident Coordinator
# 依赖与触发: 上游: AuthService, WorldGatewayFSM, UnifiedProtocolDispatcher | 下游:
# AuthoritativeHudSyncService, SaveDataAccessLayer | 配置: config/domains/world_state/core.json
# 职责说明: 托管后端全 11 环会话运行时真源，维持主页 HUD 常驻状态拉取、脏标节流事件推送、真实多域存盘提供者挂载与退出对称回收。
# 退出语义与设计依据: 卡拉尔后端端到端运行规约 (Inv-SESSION-VAULT-3, Inv-ADV-PRF-002, Inv-SYMMETRIC-TEARDOWN-4)
# ==============================================================================

## WorldSessionRuntimeService：后端全链运行时会话与常驻 HUD 托管服务
class_name WorldSessionRuntimeService
extends RefCounted

## 轻量运行时存档提供者适配器（确保 WorldSessionRuntime 激活态可生成非空域快照）
class RuntimeWorldSaveProvider extends RefCounted:
	var _state_weak_reference: WeakRef = null

	func _init(owner_state: RefCounted) -> void:
		if owner_state != null:
			_state_weak_reference = weakref(owner_state)

	## 序列化当前运行时会话状态及协议瞬态记录为多域存盘快照
	func serialize() -> Dictionary:
		if _state_weak_reference == null:
			return {}
		var resolved_state: Variant = _state_weak_reference.get_ref()
		if resolved_state == null or not resolved_state.has_method("to_save_snapshot"):
			return {}
		var snapshot: Dictionary = resolved_state.call("to_save_snapshot")
		snapshot["gameplay_domain"] = GameplayDomainProtocolHandler.export_runtime_domain_state()
		snapshot["gameplay_social"] = GameplaySocialProtocolHandler.export_runtime_social_state()
		return snapshot

const DEFAULT_HUD_MINIMUM_INTERVAL_MILLISECONDS: int = 50

static var _state: RuntimeSessionState = RuntimeSessionState.new()
static var _runtime_save_provider: RuntimeWorldSaveProvider = null
static var _masked_token: PackedByteArray = PackedByteArray()
static var _token_mask_handler: Callable = Callable()
static var _token_reveal_handler: Callable = Callable()
static var _cached_hud_snapshot: AuthoritativeHudSnapshotDTO = null
static var _world_generation: int = 0
static var _world_revision: int = 0
static var _hud_min_interval_cached: int = DEFAULT_HUD_MINIMUM_INTERVAL_MILLISECONDS
static var _hud_config_version: int = -1
static var _clock_config_version: int = -1
static var _clock_hours_per_day: int = 24
static var _clock_days_per_month: int = 30
static var _clock_months_per_year: int = 12

## 注册外部安全混淆处理器（依赖倒置模式：由外层应用/基础设施注入，避免领域层逆向依赖基础设施）
static func register_token_protection_handlers(masker: Callable, revealer: Callable) -> void:
	_token_mask_handler = masker
	_token_reveal_handler = revealer

## 激活已鉴权的账号级会话上下文（切换账号或顶号重登时先剥离旧世界与旧网关残留）
static func activate_authenticated_session(account_id: String, raw_token: String = "", gateway: Variant = null) -> void:
	var previous_gateway: Variant = _state.gateway_fsm
	var is_switching_account: bool = not _state.account_id.is_empty() and _state.account_id != account_id
	if _state.world_active:
		deactivate_world_session()
	if previous_gateway != null and previous_gateway != gateway and previous_gateway.has_method("logout"):
		previous_gateway.logout()
	if is_switching_account:
		_state.reset_world_fields()
		var lifecycle_fsm: Variant = GameLifecycleManager.get_instance()
		if lifecycle_fsm != null and int(lifecycle_fsm.get_current_phase()) == GameLifecycleModel.LifecyclePhase.PAUSED:
			GameLifecycleService.set_paused_state(false, "ACCOUNT_SESSION_SWITCH")

	_state.account_id = account_id
	_state.is_authenticated = not account_id.is_empty()
	_state.session_token_hash = raw_token.sha256_text() if not raw_token.is_empty() else ""
	if raw_token.is_empty():
		_masked_token = PackedByteArray()
	elif _token_mask_handler.is_valid():
		_masked_token = _token_mask_handler.call(raw_token)
	else:
		_masked_token = raw_token.to_utf8_buffer()
	if gateway != null:
		_state.gateway_fsm = gateway

## 绑定当前网关 FSM 实例
static func bind_gateway(gateway: Variant) -> void:
	_state.gateway_fsm = gateway

## 获取当前绑定的网关 FSM 实例
static func get_gateway() -> Variant:
	return _state.gateway_fsm

## 判断当前是否存在活跃账号会话
static func has_authenticated_session() -> bool:
	return _state.is_authenticated and not _state.account_id.is_empty()

## 判断当前活跃会话是否持有真实鉴权会话令牌哈希
static func has_session_token() -> bool:
	return not _state.session_token_hash.is_empty()

## 判断当前是否正处于世界探索激活态
static func has_active_world() -> bool:
	return _state.world_active

## 获取当前绑定账号 ID
static func get_active_account_id() -> String:
	return _state.account_id

## 由运行态提供活动世界的物理键，未绑定的内部旧调用继续使用逻辑槽位。
static func resolve_save_slot_name(slot_id: String) -> String:
	if not _state.world_active or slot_id != _state.slot_id:
		return slot_id
	return SaveDataAccessLayer.scoped_slot_name(_state.account_id, _state.game_mode, _state.world_id, slot_id)

## 获取当前绑定档位槽位 ID（未绑定返回空串，绝不臆造 SLOT_01）
static func get_active_slot_id() -> String:
	return _state.slot_id

## 获取当前绑定世界 ID
static func get_active_world_id() -> String:
	return _state.world_id

## 获取当前绑定角色 ID
static func get_active_character_id() -> String:
	return _state.character_id

## 获取当前角色钱包金币余额（O(1) 标量直读）
static func get_wallet_gold() -> int:
	return _state.wallet_gold

## 获取当前角色钱包魔单晶余额（O(1) 标量直读）
static func get_wallet_mana_monocrystals() -> int:
	return _state.wallet_mana_monocrystals

## 获取当前生命值（O(1) 标量直读）
static func get_hp_current() -> float:
	return _state.hp_current

## 获取当前最大生命值（O(1) 标量直读）
static func get_hp_max() -> float:
	return _state.hp_max

## 获取当前法力值（O(1) 标量直读）
static func get_mp_current() -> float:
	return _state.mp_current

## 获取当前行动力（O(1) 标量直读）
static func get_ap_current() -> float:
	return _state.ap_current

## 获取当前活跃会话令牌（由已注入的安全混淆器或安全备用流还原）
static func get_active_session_token() -> String:
	if _masked_token.is_empty():
		return ""
	if _token_reveal_handler.is_valid():
		return str(_token_reveal_handler.call(_masked_token))
	return _masked_token.get_string_from_utf8()

## 绑定创角后的序章上下文、角色档案、活跃 DAG 会话与适配 MOD 清单（供序章推进与交接使用，退出自动销毁）
static func bind_prologue_session(
	prologue_context: Variant,
	profile: Variant = null,
	dag_session: RefCounted = null,
	adapted_manifest: Dictionary = {}
) -> void:
	_state.prologue_context = prologue_context
	if profile != null:
		_state.character_profile = profile
	if dag_session != null:
		_state.narrative_dag_session = dag_session
	if not adapted_manifest.is_empty():
		_state.adapted_mod_manifest = adapted_manifest.duplicate(true)

## 获取当前绑定的 WorldInstance 实例
static func get_world_instance() -> WorldInstance:
	return _state.world_instance as WorldInstance if (_state.world_instance is WorldInstance) else null

## 获取当前绑定的序章上下文
static func get_prologue_context() -> Variant:
	return _state.prologue_context

## 获取当前绑定的角色档案
static func get_character_profile() -> Variant:
	return _state.character_profile

## 获取当前绑定的序章 DAG 会话引擎
static func get_prologue_dag_session() -> RefCounted:
	return _state.narrative_dag_session

## 设置当前活跃 MOD 包清单与适配上下文
static func set_active_mod_context(active_mods: Array, adapted_manifest: Dictionary = {}) -> void:
	_state.active_mods = active_mods.duplicate(true)
	_state.adapted_mod_manifest = adapted_manifest.duplicate(true)

## 获取当前活跃 MOD 包标识集合
static func get_active_mods() -> Array:
	return _state.active_mods.duplicate(true)

## 获取当前已适配的 MOD 运行时清单
static func get_adapted_mod_manifest() -> Dictionary:
	return _state.adapted_mod_manifest.duplicate(true)

## 激活世界探索态，绑定实况上下文、挂载多域存盘提供者并推流首帧 HUD 快照
static func activate_world_session(session_parameters: Dictionary, should_push_initial_hud: bool = true, current_time_milliseconds: int = -1) -> AuthoritativeHudSnapshotDTO:
	# 1. 注销既有存盘提供者并初始化账号、世界与模组上下文
	_unregister_runtime_save_providers()
	if session_parameters.has("account_id") and not String(session_parameters.get("account_id", "")).is_empty():
		_state.account_id = String(session_parameters.get("account_id", ""))
	if session_parameters.has("gateway") and session_parameters.get("gateway") != null:
		_state.gateway_fsm = session_parameters.get("gateway")

	_state.world_id = String(session_parameters.get("world_id", _state.world_id))
	_state.slot_id = String(session_parameters.get("slot_id", _state.slot_id))
	_state.character_id = String(session_parameters.get("character_id", ""))
	_state.character_name = String(session_parameters.get("character_name", ""))
	var race := String(session_parameters.get("race_id", ""))
	_state.race_id = "" if race == "UNBOUND" else race
	if session_parameters.has("active_mods") and session_parameters.get("active_mods") is Array:
		_state.active_mods = (session_parameters.get("active_mods") as Array).duplicate(true)
	elif _state.gateway_fsm != null and _state.gateway_fsm.has_method("get_active_mods"):
		_state.active_mods = (_state.gateway_fsm.get_active_mods() as Array).duplicate(true)
	if session_parameters.has("adapted_mod_manifest") and session_parameters.get("adapted_mod_manifest") is Dictionary:
		_state.adapted_mod_manifest = (session_parameters.get("adapted_mod_manifest") as Dictionary).duplicate(true)
	elif _state.gateway_fsm != null and _state.gateway_fsm.has_method("get_adapted_mod_manifest"):
		_state.adapted_mod_manifest = (_state.gateway_fsm.get_adapted_mod_manifest() as Dictionary).duplicate(true)
	_state.current_location_id = String(session_parameters.get("current_location_id", ""))
	_state.game_mode = int(session_parameters.get("game_mode", WorldGatewayModel.GameMode.SINGLE_PLAYER))
	_state.level = maxi(1, int(session_parameters.get("level", 1)))

	# 2. 装载生理池、钱包账本、历法、属性与外部领域引用
	var default_max_health_points := AuthoritativeHudSyncService.get_authoritative_snapshot({}).hp_max
	var default_max_action_points := maxf(1.0, GameConfig.get_float("domains.world_state", "hud_defaults/ap_max", 10.0))
	_state.hp_max = maxf(1.0, float(session_parameters.get("hp_max", default_max_health_points)))
	_state.hp_current = maxf(0.0, float(session_parameters.get("hp_current", _state.hp_max)))
	_state.mp_max = maxf(1.0, float(session_parameters.get("mp_max", GameConfig.get_float("domains.world_state", "hud_defaults/mp_max", 50.0))))
	_state.mp_current = maxf(0.0, float(session_parameters.get("mp_current", _state.mp_max)))
	_state.ap_max = maxf(1.0, float(session_parameters.get("ap_max", default_max_action_points)))
	_state.ap_current = maxf(0.0, float(session_parameters.get("ap_current", _state.ap_max)))
	_state.wallet_gold = int(session_parameters.get("wallet_gold", 0))
	_state.wallet_mana_monocrystals = int(session_parameters.get("wallet_mana_monocrystals", 0))
	_state.unallocated_potential_points = maxi(0, int(session_parameters.get("unallocated_potential_points", 0)))
	_state.unread_mail_count = maxi(0, int(session_parameters.get("unread_mail_count", 0)))
	_state.gacha_pity_counter = maxi(0, int(session_parameters.get("gacha_pity_counter", 0)))
	_state.guild_faction_id = String(session_parameters.get("guild_faction_id", ""))
	_state.title_rank_key = String(session_parameters.get("title_rank_key", ""))
	_state.calendar_years = maxi(1, int(session_parameters.get("calendar_years", 1)))
	_state.calendar_months = clampi(int(session_parameters.get("calendar_months", 1)), 1, 12)
	_state.calendar_days = clampi(int(session_parameters.get("calendar_days", 1)), 1, 30)
	_state.travel_hours = clampi(int(session_parameters.get("travel_hours", 0)), 0, 23)
	_state.mana_density_tier = maxi(1, int(session_parameters.get("mana_density_tier", 1)))
	var raw_bulletin_brief: Variant = session_parameters.get("ops_bulletin_brief", null)
	if raw_bulletin_brief is Dictionary and not (raw_bulletin_brief as Dictionary).is_empty():
		_state.ops_bulletin_brief = (raw_bulletin_brief as Dictionary).duplicate()
	else:
		_state.ops_bulletin_brief = _build_default_ops_bulletin_brief()
	_state.active_red_dot_paths.clear()
	var raw_red_dot_paths: Variant = session_parameters.get("active_red_dot_paths", [])
	if raw_red_dot_paths is Array:
		for dot_path in raw_red_dot_paths:
			_state.active_red_dot_paths.append(str(dot_path))
	_state.quest_tracker = session_parameters.get("quest_tracker", null)

	var raw_attribute_levels: Variant = session_parameters.get("attribute_levels", session_parameters.get("attributes", {}))
	_state.attribute_levels = (raw_attribute_levels as Dictionary).duplicate() if raw_attribute_levels is Dictionary else {}
	var raw_attribute_values: Variant = session_parameters.get("attribute_values", {})
	if raw_attribute_values is Dictionary and not (raw_attribute_values as Dictionary).is_empty():
		_state.attribute_values = (raw_attribute_values as Dictionary).duplicate()
	else:
		_state.attribute_values = _compute_actual_values_from_levels(_state.race_id, _state.attribute_levels)
	_state.world_instance = session_parameters.get("world_instance", null)
	_state.character_profile = session_parameters.get("character_profile", null)
	_state.prologue_context = session_parameters.get("prologue_context", null)
	_ensure_domain_save_aggregates(session_parameters)

	# 3. 置位运行态标志、注册多域存盘提供者并发布首帧权威 HUD 快照
	var raw_providers: Variant = session_parameters.get("providers", {})
	_state.extra_providers = (raw_providers as Dictionary).duplicate() if raw_providers is Dictionary else {}
	_state.world_active = true
	_world_generation += 1
	_world_revision = 1
	_state.is_paused = false
	_state.hud_dirty = false
	_state.world_dirty = false
	_state.last_agent_action_ms = 0
	_state.last_hud_sync_ms = current_time_milliseconds if current_time_milliseconds >= 0 else Time.get_ticks_msec()
	_cached_hud_snapshot = null

	_register_runtime_save_providers()
	if should_push_initial_hud:
		return AuthoritativeHudSyncService.trigger_initial_sync(build_live_hud_context())
	return AuthoritativeHudSyncService.get_authoritative_snapshot(build_live_hud_context())

## 组装真实运行时多域存盘载荷（直接委托 SaveDataAccessLayer）
static func assemble_runtime_save_payload() -> Dictionary:
	if not _state.world_active:
		return {}
	_register_runtime_save_providers()
	return SaveDataAccessLayer.build_save_payload()

## 标记 HUD 与世界脏数据状态
static func mark_hud_dirty(should_mark_world: bool = true) -> void:
	if not _state.world_active:
		return
	_state.hud_dirty = true
	_world_revision += 1
	if should_mark_world:
		_state.world_dirty = true

## 设置战斗/过场/死亡阻断守卫态
static func set_guard_flags(is_in_combat: bool, is_in_cutscene: bool = false, is_dead: bool = false) -> void:
	_state.in_combat = is_in_combat
	_state.in_cutscene = is_in_cutscene
	_state.is_dead = is_dead

## 设置暂停挂起状态（供 ESC 菜单与 Lifecycle 服务协同）
static func set_paused(is_paused: bool) -> void:
	_state.is_paused = is_paused

## 增量应用钱包、属性或时钟突变并按最小间隔节流推送 HUD
static func apply_mutation_and_sync(mutations: Dictionary, current_time_milliseconds: int = -1, should_force_push: bool = false) -> AuthoritativeHudSnapshotDTO:
	if not _state.world_active:
		return AuthoritativeHudSyncService.get_authoritative_snapshot(mutations)
	var has_hud_changed := _apply_wallet_and_vital_mutations(mutations)
	if _apply_progression_and_meta_mutations(mutations):
		has_hud_changed = true
	if mutations.has("clock_hours_delta"):
		if _advance_calendar_hours(maxi(0, int(mutations.get("clock_hours_delta", 0)))):
			has_hud_changed = true
	if has_hud_changed:
		mark_hud_dirty(true)
	return flush_hud_sync_if_dirty(current_time_milliseconds, should_force_push)

## 应用钱包余额与生理池（HP/MP/AP）增量变更并发布突变事件
static func _apply_wallet_and_vital_mutations(mutations: Dictionary) -> bool:
	# 1. 处理金币与魔力单晶余额增量并递增强一致账本序号
	var has_changed := false
	var reason := String(mutations.get("reason", "runtime_mutation"))
	var cause := String(mutations.get("cause", "runtime_mutation"))
	if mutations.has("wallet_gold_delta"):
		var previous_gold := _state.wallet_gold
		_state.wallet_gold = maxi(0, _state.wallet_gold + int(mutations.get("wallet_gold_delta", 0)))
		_state.ledger_nonce += 1
		AuthoritativeHudSyncService.publish_wallet_mutation(_state.account_id, "gold", previous_gold, _state.wallet_gold, reason)
		has_changed = true
	if mutations.has("wallet_mana_monocrystals_delta"):
		var previous_crystals := _state.wallet_mana_monocrystals
		_state.wallet_mana_monocrystals = maxi(0, _state.wallet_mana_monocrystals + int(mutations.get("wallet_mana_monocrystals_delta", 0)))
		_state.ledger_nonce += 1
		AuthoritativeHudSyncService.publish_wallet_mutation(_state.account_id, "mana_monocrystals", previous_crystals, _state.wallet_mana_monocrystals, reason)
		has_changed = true
	# 2. 钳制并更新 HP/MP/AP 当前值并发布属性突变通知
	if mutations.has("hp_delta"):
		var previous_health_points := _state.hp_current
		_state.hp_current = clampf(_state.hp_current + float(mutations.get("hp_delta", 0.0)), 0.0, _state.hp_max)
		AuthoritativeHudSyncService.publish_stat_mutation(_state.character_id, "HP", previous_health_points, _state.hp_current, cause)
		has_changed = true
	if mutations.has("mp_delta"):
		var previous_mana_points := _state.mp_current
		_state.mp_current = clampf(_state.mp_current + float(mutations.get("mp_delta", 0.0)), 0.0, _state.mp_max)
		AuthoritativeHudSyncService.publish_stat_mutation(_state.character_id, "MP", previous_mana_points, _state.mp_current, cause)
		has_changed = true
	if mutations.has("ap_delta"):
		var previous_action_points := _state.ap_current
		_state.ap_current = clampf(_state.ap_current + float(mutations.get("ap_delta", 0.0)), 0.0, _state.ap_max)
		AuthoritativeHudSyncService.publish_stat_mutation(_state.character_id, "AP", previous_action_points, _state.ap_current, cause)
		has_changed = true
	return has_changed

## 应用角色属性增量、坐标位置、等级、潜能点、邮件计数与红点路径变更
static func _apply_progression_and_meta_mutations(mutations: Dictionary) -> bool:
	# 1. 累加基础属性字典增量并发布属性变更事件
	var has_changed := false
	var cause := String(mutations.get("cause", "runtime_mutation"))
	if mutations.has("stat_deltas") and mutations.get("stat_deltas") is Dictionary:
		var stat_deltas: Dictionary = mutations.get("stat_deltas")
		for stat_key in stat_deltas.keys():
			var previous_stat_value := float(_state.attribute_values.get(stat_key, 0.0))
			var updated_stat_value := previous_stat_value + float(stat_deltas[stat_key])
			_state.attribute_values[stat_key] = updated_stat_value
			AuthoritativeHudSyncService.publish_stat_mutation(_state.character_id, String(stat_key), previous_stat_value, updated_stat_value, cause)
			has_changed = true
	if mutations.has("stat_level_deltas") and mutations.get("stat_level_deltas") is Dictionary:
		var level_deltas: Dictionary = mutations.get("stat_level_deltas")
		for level_key in level_deltas.keys():
			var stat_name := String(level_key)
			var next_level := clampi(int(_state.attribute_levels.get(stat_name, 1)) + int(level_deltas[level_key]), AttributeConversionEngine.min_level(), AttributeConversionEngine.max_level())
			_state.attribute_levels[stat_name] = next_level
			var previous_actual := float(_state.attribute_values.get(stat_name, 0.0))
			var updated_actual := _convert_single_stat_level(_state.race_id, stat_name, next_level)
			_state.attribute_values[stat_name] = updated_actual
			AuthoritativeHudSyncService.publish_stat_mutation(_state.character_id, stat_name, previous_actual, updated_actual, cause)
			has_changed = true
	# 2. 更新位置、等级、潜能点、未读邮件与界面红点列表
	if mutations.has("location_id") or mutations.has("current_location_id"):
		_state.current_location_id = String(mutations.get("current_location_id", mutations.get("location_id", _state.current_location_id)))
		has_changed = true
	if mutations.has("level"):
		_state.level = maxi(1, int(mutations.get("level", _state.level)))
		has_changed = true
	if mutations.has("unallocated_potential_points"):
		_state.unallocated_potential_points = maxi(0, int(mutations.get("unallocated_potential_points", _state.unallocated_potential_points)))
		has_changed = true
	if mutations.has("unread_mail_count"):
		_state.unread_mail_count = maxi(0, int(mutations.get("unread_mail_count", _state.unread_mail_count)))
		has_changed = true
	elif mutations.has("unread_mail_delta"):
		_state.unread_mail_count = maxi(0, _state.unread_mail_count + int(mutations.get("unread_mail_delta", 0)))
		has_changed = true
	if mutations.has("active_red_dot_paths") and mutations.get("active_red_dot_paths") is Array:
		_state.active_red_dot_paths.clear()
		for dot_path in (mutations.get("active_red_dot_paths") as Array):
			_state.active_red_dot_paths.append(str(dot_path))
		has_changed = true
	return has_changed

## 按配置版本号读取基础设施统一历法进位规则缓存
static func _ensure_clock_limits_fresh() -> void:
	var config_version: int = GameConfig.config_reload_version()
	if _clock_config_version == config_version:
		return
	_clock_hours_per_day = maxi(1, GameConfig.get_int("infrastructure.clock", "hours_per_day", 24))
	_clock_days_per_month = maxi(1, GameConfig.get_int("infrastructure.clock", "days_per_month", 30))
	_clock_months_per_year = maxi(1, GameConfig.get_int("infrastructure.clock", "months_per_year", 12))
	_clock_config_version = config_version

## 推进世界行军小时并按 infrastructure.clock 配置进位更新历法与关联 WorldInstance
static func _advance_calendar_hours(delta_hours: int) -> bool:
	if delta_hours <= 0:
		return false
	_ensure_clock_limits_fresh()
	var total_hours := _state.travel_hours + delta_hours
	@warning_ignore("integer_division")
	var add_days := total_hours / _clock_hours_per_day
	_state.travel_hours = total_hours % _clock_hours_per_day
	if add_days > 0:
		var day_zero := (_state.calendar_days - 1) + add_days
		@warning_ignore("integer_division")
		var add_months := day_zero / _clock_days_per_month
		_state.calendar_days = (day_zero % _clock_days_per_month) + 1
		if add_months > 0:
			var month_zero := (_state.calendar_months - 1) + add_months
			@warning_ignore("integer_division")
			_state.calendar_years += month_zero / _clock_months_per_year
			_state.calendar_months = (month_zero % _clock_months_per_year) + 1
	_sync_calendar_to_world_instance(delta_hours)
	var environment := WorldCalendarEnvironmentResolver.resolve_environment(
		_state.calendar_years, _state.calendar_months, _state.calendar_days, _state.travel_hours, _state.mana_density_tier
	)
	AuthoritativeHudSyncService.publish_clock_tick(environment)
	return true

## 将推进后的历法与小时同步写回绑定 WorldInstance 的 world_time 字段并在已加载仓储时原子落盘
static func _sync_calendar_to_world_instance(delta_hours: int) -> void:
	if not (_state.world_instance is WorldInstance):
		return
	var active_world := _state.world_instance as WorldInstance
	active_world.world_time["year"] = _state.calendar_years
	active_world.world_time["month"] = _state.calendar_months
	active_world.world_time["day"] = _state.calendar_days
	active_world.world_time["tick"] = maxi(0, int(active_world.world_time.get("tick", 0)) + delta_hours)
	var archive_repository := WorldArchiveRepository.get_instance()
	if archive_repository != null and archive_repository.is_loaded() and not active_world.world_id.is_empty():
		archive_repository.save_world(active_world)

## 按配置重载版本号读取并缓存 HUD 最小推流间隔（毫秒）
static func _resolve_hud_min_interval_ms() -> int:
	var config_version: int = GameConfig.config_reload_version()
	if _hud_config_version != config_version:
		_hud_min_interval_cached = maxi(0, GameConfig.get_int("domains.world_state", "hud_sync/min_interval_ms", 50))
		_hud_config_version = config_version
	return _hud_min_interval_cached

## 由后端模拟宿主提交已推进的游戏时间，并刷出等待节流窗口的 HUD。
static func advance_from_simulation(elapsed_game_hours: int, current_time_milliseconds: int = -1) -> void:
	if not _state.world_active or _state.is_paused:
		return
	if elapsed_game_hours > 0 and _advance_calendar_hours(elapsed_game_hours):
		mark_hud_dirty(true)
	if _state.hud_dirty:
		flush_hud_sync_if_dirty(current_time_milliseconds)

## 按配置最小推送周期刷新脏标 HUD 快照，先短路节流与非脏路径以消除无效快照构造
static func flush_hud_sync_if_dirty(current_time_milliseconds: int = -1, should_force_push: bool = false) -> AuthoritativeHudSnapshotDTO:
	if not _state.world_active:
		return AuthoritativeHudSyncService.get_authoritative_snapshot(build_live_hud_context())
	if not _state.hud_dirty:
		if _cached_hud_snapshot == null:
			_cached_hud_snapshot = AuthoritativeHudSyncService.get_authoritative_snapshot(build_live_hud_context())
		return _cached_hud_snapshot
	var effective_time_milliseconds := current_time_milliseconds if current_time_milliseconds >= 0 else Time.get_ticks_msec()
	var minimum_interval_milliseconds := _resolve_hud_min_interval_ms()
	if not should_force_push and (effective_time_milliseconds - _state.last_hud_sync_ms) < minimum_interval_milliseconds:
		if _cached_hud_snapshot == null:
			_cached_hud_snapshot = AuthoritativeHudSyncService.get_authoritative_snapshot(build_live_hud_context())
		return _cached_hud_snapshot
	var live_context := build_live_hud_context()
	var snapshot := AuthoritativeHudSyncService.get_authoritative_snapshot(live_context)
	AuthoritativeHudSyncService.publish_hud_snapshot(snapshot)
	_state.hud_dirty = false
	_state.last_hud_sync_ms = effective_time_milliseconds
	_cached_hud_snapshot = snapshot
	return snapshot

## 构造当前活跃会话的真实 HUD 聚合上下文字典（完全由运行时状态驱动）
static func build_live_hud_context() -> Dictionary:
	# 汇总身份、生理池、钱包、属性、历法、运营公告与任务追踪字段
	return {
		"account_id": _state.account_id,
		"world_generation": _world_generation if _state.world_active else 0,
		"world_revision": _world_revision if _state.world_active else 0,
		"character_id": _state.character_id,
		"character_name": _state.character_name,
		"race_id": _state.race_id,
		"current_location_id": _state.current_location_id,
		"game_mode": _state.game_mode,
		"level": _state.level,
		"hp_current": _state.hp_current,
		"hp_max": _state.hp_max,
		"mp_current": _state.mp_current,
		"mp_max": _state.mp_max,
		"ap_current": _state.ap_current,
		"ap_max": _state.ap_max,
		"wallet_gold": _state.wallet_gold,
		"wallet_mana_monocrystals": _state.wallet_mana_monocrystals,
		"ledger_nonce": _state.ledger_nonce,
		"attribute_values": _state.attribute_values.duplicate(),
		"attribute_levels": _state.attribute_levels.duplicate(),
		"unallocated_potential_points": _state.unallocated_potential_points,
		"title_rank_key": _state.title_rank_key,
		"calendar_years": _state.calendar_years,
		"calendar_months": _state.calendar_months,
		"calendar_days": _state.calendar_days,
		"travel_hours": _state.travel_hours,
		"mana_density_tier": _state.mana_density_tier,
		"unread_mail_count": _state.unread_mail_count,
		"gacha_pity_counter": _state.gacha_pity_counter,
		"guild_faction_id": _state.guild_faction_id,
		"ops_bulletin_brief": _state.ops_bulletin_brief.duplicate(),
		"active_red_dot_paths": _state.active_red_dot_paths.duplicate(),
		"quest_tracker": _state.quest_tracker
	}

## 拉取当前真实权威 HUD 快照
static func pull_authoritative_hud_snapshot() -> AuthoritativeHudSnapshotDTO:
	return AuthoritativeHudSyncService.get_authoritative_snapshot(build_live_hud_context())

## 构建 ESC 系统菜单后端权威状态视图
static func get_esc_menu_state() -> Dictionary:
	return {
		"world_active": _state.world_active,
		"account_id": _state.account_id,
		"world_id": _state.world_id,
		"slot_id": _state.slot_id,
		"character_id": _state.character_id,
		"game_mode": _state.game_mode,
		"dirty_pending": _state.world_dirty or _state.hud_dirty,
		"in_combat": _state.in_combat,
		"in_cutscene": _state.in_cutscene,
		"is_dead": _state.is_dead,
		"is_paused": _state.is_paused,
		"allowed_actions": GameConfig.get_array("domains.world_state", "esc_menu/allowed_actions", [])
	}

## 清除持久化脏标记（由真实存盘成功后调用）
static func clear_world_dirty() -> void:
	_state.world_dirty = false

## 退出世界探索并注销运行时多域存盘提供者
static func deactivate_world_session() -> void:
	_unregister_runtime_save_providers()
	_state.reset_world_fields()
	GameplayDomainProtocolHandler.clear_runtime_state()
	GameplaySocialProtocolHandler.clear_runtime_state()
	_cached_hud_snapshot = null

## 注销账号级运行时上下文与网关引用
static func revoke_account_session() -> void:
	_unregister_runtime_save_providers()
	_state.reset_all()
	GameplayDomainProtocolHandler.clear_runtime_state()
	GameplaySocialProtocolHandler.clear_runtime_state()
	_runtime_save_provider = null
	_masked_token = PackedByteArray()
	_cached_hud_snapshot = null

## 重置测试运行时状态（与 revoke_account_session 等价，保持测试隔离）
static func reset_for_tests() -> void:
	revoke_account_session()

## 从多域存盘快照还原世界会话及玩法/社交协议运行时状态
static func restore_runtime_save_snapshot(raw_snapshot: Variant) -> Dictionary:
	if not (raw_snapshot is Dictionary):
		return {}
	var snapshot: Dictionary = raw_snapshot as Dictionary
	_state.apply_save_snapshot(snapshot)
	var domain_state: Variant = snapshot.get("gameplay_domain", null)
	if domain_state is Dictionary:
		GameplayDomainProtocolHandler.restore_runtime_domain_state(domain_state as Dictionary)
	var social_state: Variant = snapshot.get("gameplay_social", null)
	if social_state is Dictionary:
		GameplaySocialProtocolHandler.restore_runtime_social_state(social_state as Dictionary)
	_cached_hud_snapshot = null
	return snapshot

## 向 SaveDataAccessLayer 注册当前世界会话关联的多域存盘提供者与恢复消费者
static func _register_runtime_save_providers() -> void:
	if _runtime_save_provider == null:
		_runtime_save_provider = RuntimeWorldSaveProvider.new(_state)
	var keys_to_track: Array[String] = []
	if _state.character_profile != null:
		SaveDataAccessLayer.register_provider("account", _state.character_profile)
		keys_to_track.append("account")
	if _state.prologue_context != null:
		SaveDataAccessLayer.register_provider("character_creation", _state.prologue_context)
		keys_to_track.append("character_creation")
	if _state.world_instance != null:
		SaveDataAccessLayer.register_provider("world_navigation", _state.world_instance)
		keys_to_track.append("world_navigation")
	if _state.wearable_inventory != null:
		SaveDataAccessLayer.register_provider("inventory", _state.wearable_inventory)
		SaveDataAccessLayer.register_consumer("inventory", Callable(WorldSessionRuntimeService, "restore_inventory_snapshot"))
		keys_to_track.append("inventory")
	if _state.physiology_sheet != null:
		SaveDataAccessLayer.register_provider("lifecycle_physiology", _state.physiology_sheet)
		SaveDataAccessLayer.register_consumer("lifecycle_physiology", Callable(WorldSessionRuntimeService, "restore_physiology_snapshot"))
		keys_to_track.append("lifecycle_physiology")
	SaveDataAccessLayer.register_provider("game_settings", GameSettingsProtocolHandler.get_active_settings())
	SaveDataAccessLayer.register_consumer("game_settings", Callable(GameSettingsProtocolHandler, "restore_runtime_settings_snapshot"))
	keys_to_track.append("game_settings")
	SaveDataAccessLayer.register_provider("world_state", _runtime_save_provider)
	SaveDataAccessLayer.register_consumer("world_state", Callable(WorldSessionRuntimeService, "restore_runtime_save_snapshot"))
	keys_to_track.append("world_state")
	for extra_key in _state.extra_providers.keys():
		var domain_key := String(extra_key)
		SaveDataAccessLayer.register_provider(domain_key, _state.extra_providers[extra_key])
		if not keys_to_track.has(domain_key):
			keys_to_track.append(domain_key)
	_state.registered_provider_keys = keys_to_track

## 从 SaveDataAccessLayer 注销本次会话已登记的所有多域存盘提供者
static func _unregister_runtime_save_providers() -> void:
	for provider_key in _state.registered_provider_keys:
		SaveDataAccessLayer.unregister_provider(provider_key)
	_state.registered_provider_keys.clear()

## 消费 copywriting.bulletin 构建默认运营公告摘要，避免无公告覆盖时摘要字段长期空置
static func _build_default_ops_bulletin_brief() -> Dictionary:
	var title_text := GameConfig.get_string("copywriting.bulletin", "entry_allowed/base", "")
	var maintenance_text := GameConfig.get_string("copywriting.bulletin", "maintenance_notice/base", "")
	if title_text.is_empty() and maintenance_text.is_empty():
		return {}
	return {
		"notice_id": "BULLETIN_DEFAULT",
		"title": title_text,
		"maintenance_notice": maintenance_text
	}

## 将单个 L1 属性等级经 AttributeConversionEngine 转换为 L3 实际能力值
static func _convert_single_stat_level(race_id: String, stat_name: String, stat_level: int) -> float:
	var effective_race := race_id if (not race_id.is_empty() and race_id != "UNBOUND") else "HUMAN"
	var reshape_default := AttributeConversionEngine.experience_reshape_default()
	return AttributeConversionEngine.convert_to_actual(
		effective_race, stat_name, stat_level, 0.0, reshape_default, 0.0
	)

## 按等级字典批量换算初始 L3 属性实值字典
static func _compute_actual_values_from_levels(race_id: String, levels_map: Dictionary) -> Dictionary:
	var resolved_values := {}
	for stat_key in levels_map.keys():
		var stat_name := String(stat_key)
		resolved_values[stat_name] = _convert_single_stat_level(race_id, stat_name, int(levels_map[stat_key]))
	return resolved_values

## 按需懒初始化并同步随身背包与角色生理表多域存盘聚合体
static func _ensure_domain_save_aggregates(session_parameters: Dictionary) -> void:
	var raw_inventory: Variant = session_parameters.get("wearable_inventory", null)
	if raw_inventory is WearableInventoryAggregate:
		_state.wearable_inventory = raw_inventory as WearableInventoryAggregate
	else:
		_state.wearable_inventory = WearableInventoryAggregate.new()
	_state.wearable_inventory.owner_account_id = _state.account_id
	var raw_physiology: Variant = session_parameters.get("physiology", null)
	if raw_physiology is CharacterPhysiologySheet:
		_state.physiology_sheet = raw_physiology as CharacterPhysiologySheet
	else:
		_state.physiology_sheet = CharacterPhysiologySheet.new()
		_state.physiology_sheet.race_id = _state.race_id if not _state.race_id.is_empty() else "HUMAN"
		_state.physiology_sheet.attribute_levels = _state.attribute_levels.duplicate()

## 从多域存盘快照还原随身背包聚合状态
static func restore_inventory_snapshot(raw_snapshot: Variant) -> void:
	if not (raw_snapshot is Dictionary):
		return
	var payload := raw_snapshot as Dictionary
	if not payload.has("storage_payloads"):
		return
	if _state.wearable_inventory == null:
		_state.wearable_inventory = WearableInventoryAggregate.new()
	_state.wearable_inventory.restore(payload)

## 从多域存盘快照还原角色生理表状态并同步属性等级与实值
static func restore_physiology_snapshot(raw_snapshot: Variant) -> void:
	if not (raw_snapshot is Dictionary):
		return
	var payload := raw_snapshot as Dictionary
	if _state.physiology_sheet == null:
		_state.physiology_sheet = CharacterPhysiologySheet.new()
	var saved_levels: Variant = payload.get("attribute_levels", null)
	if saved_levels is Dictionary:
		_state.physiology_sheet.attribute_levels = (saved_levels as Dictionary).duplicate()
	var saved_race := str(payload.get("race_id", _state.physiology_sheet.race_id))
	if not saved_race.is_empty():
		_state.physiology_sheet.race_id = saved_race
	if payload.has("heart_core_integrity"):
		_state.physiology_sheet.heart_core_integrity = float(payload.get("heart_core_integrity", _state.physiology_sheet.heart_core_integrity))
	if payload.has("somatic_function"):
		_state.physiology_sheet.somatic_function = float(payload.get("somatic_function", _state.physiology_sheet.somatic_function))
	if payload.has("mental_stress_factor"):
		_state.physiology_sheet.mental_stress_factor = float(payload.get("mental_stress_factor", _state.physiology_sheet.mental_stress_factor))
	if payload.has("raw_chronological_age"):
		_state.physiology_sheet.raw_chronological_age = float(payload.get("raw_chronological_age", _state.physiology_sheet.raw_chronological_age))

## 校验并更新单调递减防重放 Agent 动作序列时间戳（0 表示免校验测试帧）
static func check_and_advance_agent_sequence(client_timestamp_ms: int) -> bool:
	if not GameConfig.get_bool("domains.world_state", "agent_action_channel/reject_on_stale_sequence", true):
		return true
	if client_timestamp_ms <= 0:
		return true
	if client_timestamp_ms < _state.last_agent_action_ms:
		return false
	_state.last_agent_action_ms = client_timestamp_ms
	return true

## 将 AgentActionExecutionSolver 的成功求解结果回写提交至后端权威运行时态
static func commit_agent_directive_outcome(
	directive_id: String,
	action_parameters: Dictionary,
	mutated_snapshot: AuthoritativeHudSnapshotDTO
) -> void:
	if not _state.world_active or mutated_snapshot == null:
		return
	match directive_id:
		"ALLOCATE_POTENTIAL_STAT":
			var target_stat := str(action_parameters.get("stat_target", "STR"))
			var points := maxi(1, int(action_parameters.get("points", 1)))
			_state.unallocated_potential_points = maxi(0, mutated_snapshot.unallocated_potential_points)
			var current_level := int(_state.attribute_levels.get(target_stat, 1))
			var updated_level := clampi(current_level + points, AttributeConversionEngine.min_level(), AttributeConversionEngine.max_level())
			_state.attribute_levels[target_stat] = updated_level
			var previous_actual := float(_state.attribute_values.get(target_stat, 0.0))
			var recomputed_actual := _convert_single_stat_level(_state.race_id, target_stat, updated_level)
			_state.attribute_values[target_stat] = recomputed_actual
			if _state.physiology_sheet != null:
				_state.physiology_sheet.attribute_levels[target_stat] = updated_level
			AuthoritativeHudSyncService.publish_stat_mutation(_state.character_id, target_stat, previous_actual, recomputed_actual, "AGENT_POTENTIAL_ALLOCATION")
			mark_hud_dirty(true)
			flush_hud_sync_if_dirty(-1, true)
		"REST_AND_ADVANCE_TIME":
			_state.ap_current = _state.ap_max
			_state.hp_current = _state.hp_max
			var rest_hours := maxi(1, int(action_parameters.get("rest_hours", 6)))
			_advance_calendar_hours(rest_hours)
			mark_hud_dirty(true)
			flush_hud_sync_if_dirty(-1, true)
		"CLAIM_QUEST_OBJECTIVE":
			if _state.quest_tracker is ActiveQuestTrackerDTO:
				(_state.quest_tracker as ActiveQuestTrackerDTO).is_completable = false
			var gold_gain := maxi(0, mutated_snapshot.wallet_gold - _state.wallet_gold)
			if gold_gain > 0:
				apply_mutation_and_sync({"wallet_gold_delta": gold_gain, "reason": "AGENT_CLAIM_QUEST"}, -1, true)
			else:
				mark_hud_dirty(true)
				flush_hud_sync_if_dirty(-1, true)
		"MARK_MAIL_READ":
			apply_mutation_and_sync({"unread_mail_delta": -1}, -1, true)

## 同步更新运行时活跃任务追踪 DTO 并推流 HUD
static func update_quest_tracker_state(quest_id: String, target_status: String, current_count: int = 0, target_count: int = 1) -> void:
	if not _state.world_active or quest_id.is_empty():
		return
	if not (_state.quest_tracker is ActiveQuestTrackerDTO):
		_state.quest_tracker = ActiveQuestTrackerDTO.new()
	var tracker := _state.quest_tracker as ActiveQuestTrackerDTO
	var safe_target := maxi(1, target_count)
	tracker.tracked_quest_id = quest_id
	tracker.is_completable = (target_status == "COMPLETABLE" or target_status == "CLAIMABLE")
	tracker.side_quest = {
		"quest_id": quest_id,
		"status": target_status,
		"current_count": clampi(current_count, 0, safe_target),
		"target_count": safe_target
	}
	mark_hud_dirty(true)
	flush_hud_sync_if_dirty(-1, false)

## 设置并同步当前抽卡保底计数器至运行时快照
static func set_gacha_pity_counter(pity_count: int) -> void:
	_state.gacha_pity_counter = maxi(0, pity_count)
	if _state.world_active:
		mark_hud_dirty(true)

## 获取当前运行时抽卡保底计数
static func get_gacha_pity_counter() -> int:
	return _state.gacha_pity_counter

## 设置并同步当前玩家所属公会阵营标识至运行时快照
static func set_guild_faction_id(guild_id: String) -> void:
	_state.guild_faction_id = guild_id
	if _state.world_active:
		mark_hud_dirty(true)
