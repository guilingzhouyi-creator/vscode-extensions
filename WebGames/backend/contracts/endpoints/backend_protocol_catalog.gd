# ==============================================================================
# 模块归属: 跨端协议契约层 (Contracts · 全域协议端点汇总目录)
# 文件路径: res://backend/contracts/endpoints/backend_protocol_catalog.gd
# 架构定位: Single Source of Truth Endpoint Registry
# 依赖与触发: 上游: 契约守卫测试, 协议文档与门禁 | 下游: ProtocolEndpointDescriptor, 各 *Protocol 常量契约
# 职责说明: 单源汇总全 11 条交互链路及核心玩法/社交领域的后端协议端点、鉴权策略、Boundary 映射与 UI 接线状态
# 退出语义与设计依据: 纯只读契约目录；设计依据: 防遗漏接线四向规范与单源协议治理契约
# ==============================================================================

## BackendProtocolCatalog：全域后端对外协议端点与四向接线状态唯一真源目录
class_name BackendProtocolCatalog
extends RefCounted

static var _cached_endpoints: Array[ProtocolEndpointDescriptor] = []
static var _cached_index: Dictionary = {}

## 获取全量后端协议端点描述符只读数组（惰性初始化缓存，热路径零堆分配）
static func get_all_endpoints() -> Array[ProtocolEndpointDescriptor]:
	_ensure_catalog_initialized()
	return _cached_endpoints

## 按 <domain>:<action_type> 检索端点描述符，未登记时返回 null
static func find_endpoint(domain: String, action_type: String) -> ProtocolEndpointDescriptor:
	_ensure_catalog_initialized()
	var composite_key := "%s:%s" % [domain, action_type]
	return _cached_index.get(composite_key, null) as ProtocolEndpointDescriptor

## 返回所有标记为 DEFERRED 的待接线端点字典摘要列表
static func list_deferred_endpoints() -> Array[Dictionary]:
	_ensure_catalog_initialized()
	var deferred_list: Array[Dictionary] = []
	for descriptor in _cached_endpoints:
		if descriptor.ui_wiring_policy == ProtocolEndpointDescriptor.UI_WIRING_DEFERRED:
			deferred_list.append(descriptor.to_dto())
	return deferred_list

## 校验全目录复合键唯一性与每个端点描述符完整性
static func validate_catalog() -> Dictionary:
	_ensure_catalog_initialized()
	var seen_keys: Dictionary = {}
	var error_entries: Array[String] = []
	var empty_errors_fallback: Array = []
	for descriptor in _cached_endpoints:
		var composite_key := descriptor.endpoint_key()
		if seen_keys.has(composite_key):
			error_entries.append("ERR_DUPLICATE_ENDPOINT:" + composite_key)
		seen_keys[composite_key] = true
		var check_outcome := descriptor.validate_integrity()
		if not bool(check_outcome.get("valid", false)):
			error_entries.append("%s:%s" % [composite_key, ",".join(check_outcome.get("errors", empty_errors_fallback))])
	return {
		"valid": error_entries.is_empty(),
		"total_count": _cached_endpoints.size(),
		"errors": error_entries
	}

## 清理测试期静态缓存
static func reset_cache_for_tests() -> void:
	_cached_endpoints.clear()
	_cached_index.clear()

## 懒加载初始化协议端点目录与查找索引
static func _ensure_catalog_initialized() -> void:
	if not _cached_endpoints.is_empty():
		return
	_append_account_and_gateway_endpoints(_cached_endpoints)
	_append_creation_hud_and_esc_endpoints(_cached_endpoints)
	_append_lifecycle_and_settings_endpoints(_cached_endpoints)
	_append_gameplay_and_social_endpoints(_cached_endpoints)
	for descriptor in _cached_endpoints:
		_cached_index[descriptor.endpoint_key()] = descriptor

## 向目标数组追加一条协议端点描述符
static func _add_entry(
	target_list: Array[ProtocolEndpointDescriptor],
	target_domain: String,
	target_action: String,
	target_link: String,
	target_auth: String,
	target_actor: String,
	target_service: String,
	target_method: String,
	target_ui_policy: String,
	target_deferred_phase: String = ""
) -> void:
	target_list.append(ProtocolEndpointDescriptor.create_descriptor(
		target_domain, target_action, target_link, target_auth, target_actor,
		target_service, target_method, target_ui_policy, target_deferred_phase
	))

## 注册账号鉴权与世界网关（含模组管理）协议端点
static func _append_account_and_gateway_endpoints(target_list: Array[ProtocolEndpointDescriptor]) -> void:
	const LINK_01 := "LINK_01_ACCOUNT_AUTH"
	const LINK_02 := "LINK_02_WORLD_GATEWAY"
	const LINK_08 := "LINK_08_SWITCH_GATEWAY"
	const LINK_09 := "LINK_09_ACCOUNT_LOGOUT"
	const AUTH_ANON := ProtocolEndpointDescriptor.AUTH_ANONYMOUS_ALLOWED
	const AUTH_REQ := ProtocolEndpointDescriptor.AUTH_REQUIRED
	const HUMAN_ONLY := ProtocolEndpointDescriptor.ACTOR_HUMAN_ONLY
	const UI_REQ := ProtocolEndpointDescriptor.UI_WIRING_REQUIRED
	const UI_DEF := ProtocolEndpointDescriptor.UI_WIRING_DEFERRED

	# 1. 账号鉴权与角色槽位管理端点
	_add_entry(target_list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_REGISTER_ACCOUNT, LINK_01, AUTH_ANON, HUMAN_ONLY, "auth", "register_async", UI_REQ)
	_add_entry(target_list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_LOGIN_LOCAL, LINK_01, AUTH_ANON, HUMAN_ONLY, "auth", "login_async", UI_REQ)
	_add_entry(target_list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_LOGIN_COMPOSITE, LINK_01, AUTH_ANON, HUMAN_ONLY, "auth", "login_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_LOGIN_GUEST, LINK_01, AUTH_ANON, HUMAN_ONLY, "auth", "login_guest_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_LIST_CHARACTERS, LINK_01, AUTH_REQ, HUMAN_ONLY, "auth", "get_characters_async", UI_REQ)
	_add_entry(target_list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_CLEAR_SLOT, LINK_01, AUTH_REQ, HUMAN_ONLY, "auth", "clear_slot_async", UI_REQ)
	_add_entry(target_list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_LOGOUT_ACCOUNT, LINK_09, AUTH_REQ, HUMAN_ONLY, "auth", "logout_async", UI_REQ)
	_add_entry(target_list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_GET_ACCOUNT_HOME_VIEW_MODEL, LINK_10, AUTH_ANON, HUMAN_ONLY, "auth", "get_account_home_async", UI_DEF, "M137_UI_WIRING")

	# 2. 世界网关、实境校验与模组编排端点
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_ENTER_GATEWAY, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "enter_gateway_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_PROBE_MODES, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "probe_modes_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_LIST_WORLDS, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "list_worlds_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_SELECT_MODE, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "select_mode_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_SELECT_OR_CREATE_WORLD, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "select_or_create_world_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_ATTACH_READY_CHARACTER, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "attach_ready_character_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_ENTER_WORLD, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "enter_world_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_DELETE_WORLD, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "delete_world_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_EXIT_WORLD_TO_GATEWAY, LINK_07, AUTH_REQ, HUMAN_ONLY, "world", "exit_world_to_gateway_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_SWITCH_GATEWAY_MODE, LINK_08, AUTH_REQ, HUMAN_ONLY, "world", "switch_gateway_mode_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_DISCOVER_MODS, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "discover_mods_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_PRECHECK_MODS, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "precheck_mod_stack_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_LIST_INSTALLED_MODS, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "list_installed_mods_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_SET_MOD_SELECTION, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "set_mod_selection_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_GET_WORLD_MOD_DIAGNOSTICS, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "get_world_mod_diagnostics_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_VERIFY_REALM_MANIFEST, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "verify_realm_manifest_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_LIST_REMOTE_REALMS, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "list_remote_realms_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_CREATE_MOD_PACK, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "create_mod_pack_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_PACK_MOD_KMOD, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "pack_mod_kmod_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_INSTALL_MOD_PACK, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "install_mod_pack_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_DELETE_MOD_PACK, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "delete_mod_pack_async", UI_REQ)
	_add_entry(target_list, WorldGatewayProtocol.DOMAIN, WorldGatewayProtocol.ACTION_UPDATE_MOD_MANIFEST, LINK_02, AUTH_REQ, HUMAN_ONLY, "world", "update_mod_manifest_async", UI_REQ)

const LINK_07 := "LINK_07_EXIT_WORLD"
const LINK_10 := "LINK_10_ACCOUNT_HOME"

## 注册捏人创角、序章推进、常驻 HUD 与 ESC 菜单协议端点
static func _append_creation_hud_and_esc_endpoints(target_list: Array[ProtocolEndpointDescriptor]) -> void:
	const LINK_03 := "LINK_03_CHARACTER_CREATION"
	const LINK_04 := "LINK_04_PROLOGUE"
	const LINK_05 := "LINK_05_RESIDENT_HUD"
	const LINK_06 := "LINK_06_ESC_MENU"
	const AUTH_ANON := ProtocolEndpointDescriptor.AUTH_ANONYMOUS_ALLOWED
	const AUTH_REQ := ProtocolEndpointDescriptor.AUTH_REQUIRED
	const HUMAN_ONLY := ProtocolEndpointDescriptor.ACTOR_HUMAN_ONLY
	const BOTH_ACTORS := ProtocolEndpointDescriptor.ACTOR_HUMAN_AND_AGENT
	const UI_REQ := ProtocolEndpointDescriptor.UI_WIRING_REQUIRED
	const UI_DEF := ProtocolEndpointDescriptor.UI_WIRING_DEFERRED
	const UI_AGENT := ProtocolEndpointDescriptor.UI_WIRING_AGENT_OR_TEST_ONLY

	# 1. 角色创建与序章推进端点
	_add_entry(target_list, CharacterPrologueProtocol.DOMAIN_CHARACTER_CREATION, CharacterPrologueProtocol.ACTION_GET_CREATION_UI_SNAPSHOT, LINK_03, AUTH_REQ, HUMAN_ONLY, "character", "get_creation_ui_snapshot_async", UI_REQ)
	_add_entry(target_list, CharacterPrologueProtocol.DOMAIN_CHARACTER_CREATION, CharacterPrologueProtocol.ACTION_ROLL_CHARACTER_PREVIEW, LINK_03, AUTH_REQ, HUMAN_ONLY, "character", "roll_destiny_preview_async", UI_REQ)
	_add_entry(target_list, CharacterPrologueProtocol.DOMAIN_CHARACTER_CREATION, CharacterPrologueProtocol.ACTION_CREATE_AUTHORITATIVE_CHARACTER, LINK_03, AUTH_REQ, HUMAN_ONLY, "character", "create_character_async", UI_REQ)

	_add_entry(target_list, CharacterPrologueProtocol.DOMAIN_PROLOGUE, CharacterPrologueProtocol.ACTION_START_PROLOGUE, LINK_04, AUTH_REQ, HUMAN_ONLY, "prologue", "start_prologue_async", UI_REQ)
	_add_entry(target_list, CharacterPrologueProtocol.DOMAIN_PROLOGUE, CharacterPrologueProtocol.ACTION_GET_PROLOGUE_STATE, LINK_04, AUTH_REQ, HUMAN_ONLY, "prologue", "get_prologue_state_async", UI_REQ)
	_add_entry(target_list, CharacterPrologueProtocol.DOMAIN_PROLOGUE, CharacterPrologueProtocol.ACTION_ADVANCE_PROLOGUE, LINK_04, AUTH_REQ, HUMAN_ONLY, "prologue", "advance_prologue_async", UI_REQ)
	_add_entry(target_list, CharacterPrologueProtocol.DOMAIN_PROLOGUE, CharacterPrologueProtocol.ACTION_COMPLETE_PROLOGUE, LINK_04, AUTH_REQ, HUMAN_ONLY, "prologue", "complete_prologue_async", UI_REQ)
	_add_entry(target_list, CharacterPrologueProtocol.DOMAIN_PROLOGUE, CharacterPrologueProtocol.ACTION_SKIP_PROLOGUE, LINK_04, AUTH_REQ, HUMAN_ONLY, "prologue", "complete_prologue_async", UI_REQ)

	# 2. 常驻 HUD 与 ESC 菜单控制端点
	_add_entry(target_list, HudResidentProtocol.DOMAIN, HudResidentProtocol.ACTION_PULL_HUD_SNAPSHOT, LINK_05, AUTH_REQ, BOTH_ACTORS, "hud_sync", "pull_authoritative_snapshot_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, HudResidentProtocol.DOMAIN, HudResidentProtocol.ACTION_TICK_WORLD_CLOCK, LINK_05, AUTH_REQ, BOTH_ACTORS, "hud_sync", "tick_world_clock_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, HudResidentProtocol.DOMAIN, HudResidentProtocol.ACTION_AGENT_STEP, LINK_05, AUTH_REQ, BOTH_ACTORS, "hud_sync", "dispatch_hud_directive_async", UI_AGENT)

	_add_entry(target_list, EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_GET_MENU_STATE, LINK_06, AUTH_REQ, HUMAN_ONLY, "esc_menu", "get_menu_state_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_QUERY_READINESS, LINK_06, AUTH_ANON, HUMAN_ONLY, "esc_menu", "query_readiness_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_SAVE_GAME, LINK_06, AUTH_REQ, HUMAN_ONLY, "esc_menu", "request_save_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_EXIT_TO_GATEWAY, LINK_06, AUTH_REQ, HUMAN_ONLY, "esc_menu", "exit_to_gateway_async", UI_REQ)
	_add_entry(target_list, EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_QUIT_GAME, LINK_06, AUTH_REQ, HUMAN_ONLY, "esc_menu", "quit_game_async", UI_REQ)
	_add_entry(target_list, EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_PAUSE_GAME, LINK_06, AUTH_REQ, HUMAN_ONLY, "esc_menu", "pause_game_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_RESUME_GAME, LINK_06, AUTH_REQ, HUMAN_ONLY, "esc_menu", "resume_game_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, EscMenuProtocol.DOMAIN, EscMenuProtocol.ACTION_APPLY_SETTINGS, LINK_06, AUTH_REQ, HUMAN_ONLY, "esc_menu", "apply_settings_async", UI_DEF, "M137_UI_WIRING")

## 注册生命周期停机与游戏设置协议端点
static func _append_lifecycle_and_settings_endpoints(target_list: Array[ProtocolEndpointDescriptor]) -> void:
	const LINK_11 := "LINK_11_LIFECYCLE_SHUTDOWN"
	const LINK_SETTINGS := "LINK_SETTINGS_CENTER"
	const AUTH_ANON := ProtocolEndpointDescriptor.AUTH_ANONYMOUS_ALLOWED
	const AUTH_REQ := ProtocolEndpointDescriptor.AUTH_REQUIRED
	const HUMAN_ONLY := ProtocolEndpointDescriptor.ACTOR_HUMAN_ONLY
	const UI_REQ := ProtocolEndpointDescriptor.UI_WIRING_REQUIRED
	const UI_DEF := ProtocolEndpointDescriptor.UI_WIRING_DEFERRED

	_add_entry(target_list, LifecycleProtocol.DOMAIN_LIFECYCLE, LifecycleProtocol.ACTION_PAUSE_GAME, LINK_11, AUTH_REQ, HUMAN_ONLY, "lifecycle", "pause_game_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, LifecycleProtocol.DOMAIN_LIFECYCLE, LifecycleProtocol.ACTION_RESUME_GAME, LINK_11, AUTH_REQ, HUMAN_ONLY, "lifecycle", "resume_game_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, LifecycleProtocol.DOMAIN_LIFECYCLE, LifecycleProtocol.ACTION_LOGOUT_TO_MENU, LINK_11, AUTH_REQ, HUMAN_ONLY, "lifecycle", "logout_to_menu_async", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, LifecycleProtocol.DOMAIN_LIFECYCLE, LifecycleProtocol.ACTION_REQUEST_GRACEFUL_SHUTDOWN, LINK_11, AUTH_ANON, HUMAN_ONLY, "lifecycle", "request_graceful_shutdown_async", UI_REQ)
	_add_entry(target_list, LifecycleProtocol.DOMAIN_LIFECYCLE, LifecycleProtocol.ACTION_FORCE_SHUTDOWN, LINK_11, AUTH_REQ, HUMAN_ONLY, "lifecycle", "force_shutdown_async", UI_DEF, "M137_UI_WIRING")

	_add_entry(target_list, LifecycleProtocol.DOMAIN_GAME_SETTINGS, LifecycleProtocol.ACTION_GET_GAME_SETTINGS, LINK_SETTINGS, AUTH_REQ, HUMAN_ONLY, "game_settings", "get_settings_async", UI_REQ)
	_add_entry(target_list, LifecycleProtocol.DOMAIN_GAME_SETTINGS, LifecycleProtocol.ACTION_APPLY_GAME_SETTINGS, LINK_SETTINGS, AUTH_REQ, HUMAN_ONLY, "game_settings", "apply_settings_async", UI_REQ)
	_add_entry(target_list, LifecycleProtocol.DOMAIN_GAME_SETTINGS, LifecycleProtocol.ACTION_CONFIRM_GAME_SETTINGS, LINK_SETTINGS, AUTH_REQ, HUMAN_ONLY, "game_settings", "confirm_resolution_async", UI_REQ)
	_add_entry(target_list, LifecycleProtocol.DOMAIN_GAME_SETTINGS, LifecycleProtocol.ACTION_RESET_GAME_SETTINGS, LINK_SETTINGS, AUTH_REQ, HUMAN_ONLY, "game_settings", "reset_defaults_async", UI_REQ)

## 注册核心玩法与社交存档指令协议端点
static func _append_gameplay_and_social_endpoints(target_list: Array[ProtocolEndpointDescriptor]) -> void:
	const LINK_GAMEPLAY := "LINK_CORE_GAMEPLAY"
	const LINK_SOCIAL := "LINK_SOCIAL_SAVE_GM"
	const AUTH_REQ := ProtocolEndpointDescriptor.AUTH_REQUIRED
	const BOTH_ACTORS := ProtocolEndpointDescriptor.ACTOR_HUMAN_AND_AGENT
	const UI_REQ := ProtocolEndpointDescriptor.UI_WIRING_REQUIRED
	const UI_DEF := ProtocolEndpointDescriptor.UI_WIRING_DEFERRED

	# 1. 核心玩法子域（战斗、经济、抽卡、任务、锻造、魔导书、生态与导航）
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_COMBAT, GameplaySocialProtocol.ACTION_GET_COMBAT_SNAPSHOT, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "combat", "get_combat_snapshot_async", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_COMBAT, GameplaySocialProtocol.ACTION_CAST_SKILL, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "combat", "cast_skill_async", UI_REQ)

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_ECONOMY, GameplaySocialProtocol.ACTION_SHOP_BUY, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "economy", "dispatch_economy_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_ECONOMY, GameplaySocialProtocol.ACTION_AUCTION_BUYOUT, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "economy", "dispatch_economy_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_ECONOMY, GameplaySocialProtocol.ACTION_AUCTION_BID, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "economy", "dispatch_economy_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_ECONOMY, GameplaySocialProtocol.ACTION_SHOP_SELL, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "economy", "dispatch_economy_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_ECONOMY, GameplaySocialProtocol.ACTION_EXCHANGE_CURRENCY, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "economy", "dispatch_economy_action", UI_DEF, "M137_UI_WIRING")

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_GACHA, GameplaySocialProtocol.ACTION_PULL_GACHA, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "gacha", "purchase", UI_DEF, "M137_UI_WIRING")

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_QUEST, GameplaySocialProtocol.ACTION_ACCEPT_BOUNTY, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "quest", "accept_bounty", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_QUEST, GameplaySocialProtocol.ACTION_TRANSITION_QUEST, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "quest", "transition_status", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_QUEST, GameplaySocialProtocol.ACTION_GET_QUESTS, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "quest", "transition_status", UI_DEF, "M137_UI_WIRING")

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_CRAFTING, GameplaySocialProtocol.ACTION_CRAFT_RECIPE, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "crafting", "dispatch_crafting_action", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_CRAFTING, GameplaySocialProtocol.ACTION_ENHANCE_EQUIPMENT, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "crafting", "dispatch_crafting_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_CRAFTING, GameplaySocialProtocol.ACTION_DISMANTLE_ITEM, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "crafting", "dispatch_crafting_action", UI_REQ)

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_GRIMOIRE, GameplaySocialProtocol.ACTION_PUBLISH_GRIMOIRE, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "grimoire", "dispatch_grimoire_action", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_GRIMOIRE, GameplaySocialProtocol.ACTION_LEARN_GRIMOIRE, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "grimoire", "dispatch_grimoire_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_GRIMOIRE, GameplaySocialProtocol.ACTION_COMPILE_AST, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "grimoire", "dispatch_grimoire_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_GRIMOIRE, GameplaySocialProtocol.ACTION_CLAIM_ROYALTIES, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "grimoire", "dispatch_grimoire_action", UI_REQ)

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MONSTER_ECOLOGY, GameplaySocialProtocol.ACTION_EVALUATE_ECOLOGY, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "world", "dispatch_world_directive", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_WORLD_NAVIGATION, GameplaySocialProtocol.ACTION_ADVANCE_MARCH, LINK_GAMEPLAY, AUTH_REQ, BOTH_ACTORS, "world", "dispatch_world_directive", UI_REQ)

	# 2. 社交、存档导出与 GM 指令端点
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MAIL, GameplaySocialProtocol.ACTION_SAVE_DRAFT, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "mail", "dispatch_mail_action", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MAIL, GameplaySocialProtocol.ACTION_SEND_MAIL, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "mail", "dispatch_mail_action", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MAIL, GameplaySocialProtocol.ACTION_CLAIM_MAIL, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "mail", "claim_one", UI_DEF, "M137_UI_WIRING")

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_GUILD, GameplaySocialProtocol.ACTION_CHECK_PERMISSION, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "guild", "dispatch_guild_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_GUILD, GameplaySocialProtocol.ACTION_MANAGE_MEMBER, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "guild", "dispatch_guild_action", UI_REQ)

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MISC_EDGE, GameplaySocialProtocol.ACTION_CHECK_NAME, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "misc_edge", "dispatch_misc_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MISC_EDGE, GameplaySocialProtocol.ACTION_REGISTER_NAME, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "misc_edge", "dispatch_misc_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MISC_EDGE, GameplaySocialProtocol.ACTION_PICKUP_ALL, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "misc_edge", "dispatch_misc_action", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MISC_EDGE, GameplaySocialProtocol.ACTION_APPLY_DISGUISE, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "misc_edge", "dispatch_misc_action", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_MISC_EDGE, GameplaySocialProtocol.ACTION_SEARCH_ITEMS, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "misc_edge", "dispatch_misc_action", UI_REQ)

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_SYSTEM_SAVE, GameplaySocialProtocol.ACTION_SAVE_TO_SLOT, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "save", "dispatch_save_action", UI_DEF, "M137_UI_WIRING")
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_SYSTEM_SAVE, GameplaySocialProtocol.ACTION_EXPORT_SLOT, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "save", "dispatch_save_action", UI_REQ)
	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_SYSTEM_SAVE, GameplaySocialProtocol.ACTION_REDEEM_CDKEY, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "save", "dispatch_save_action", UI_REQ)

	_add_entry(target_list, GameplaySocialProtocol.DOMAIN_GM_COMMAND, GameplaySocialProtocol.ACTION_EXECUTE_GM_COMMAND, LINK_SOCIAL, AUTH_REQ, BOTH_ACTORS, "chat_command", "execute_command", UI_REQ)
