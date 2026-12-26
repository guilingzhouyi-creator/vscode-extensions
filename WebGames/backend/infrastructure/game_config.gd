# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · Configuration Core)
# 文件路径: res://backend/infrastructure/game_config.gd
# 架构定位: Central Configuration Center
# 依赖与触发: 上游: 全域业务域、UI表现层快照提供者 | 下游: GameConfigLoader, ConfigRouterEngine, EventBusCore
#           配置: config/**/*.json | 信号: 配置重载广播
# 职责说明: 全域配置文件的泛用加载与读取层。上层业务以「表名 + 多级路径 + 默认值回退」
#           获取数值、文案、标识与分类定义，实现全配置驱动，并支持运行时热重载与 MOD 叠层。
#           热重载采用先构表校验后原子交换策略（勿命名 reload，避免被 GDScript 内建遮蔽）。
# 退出语义与设计依据: WebGames 全配置驱动总则
# ==============================================================================

## GameConfig：Central Configuration Center
class_name GameConfig extends RefCounted

# ==============================================================================
# 一、常量与状态
# ==============================================================================

const CONFIG_DIR: String = "res://config/"

static var _tables: Dictionary = {}
static var _base_tables: Dictionary = {}
static var _base_tables_synced: bool = false
static var _active_mod_overlays: Array[String] = []
static var _active_mod_layers: Array[Dictionary] = []
static var _purged_prefixes: Array[String] = []
static var _mod_i18n_by_locale: Dictionary = {}
static var _mod_i18n_version: int = 0
static var _runtime_locale: String = ""
static var _loaded: bool = false
static var _tables_mutex: Mutex = Mutex.new()

## 路径分段解析缓存（table:path 每调用 split 重建的消除）。
## 键域 = 代码内静态字面量路径（有界）；只缓存分段不含值——热重载表值变化天然生效，
## 成功交换后仍清空为防御（表键集可能变化）。
static var _path_cache: Dictionary = {}

## 路径分段缓存上限：防运行期动态键（msg/拼接路径）无界增长
const PATH_CACHE_MAX_ENTRIES: int = 4096

## 已解析配置原始值双代轮转缓存（table -> { path -> raw_value }，所有表变更/MOD 叠层/热重载统一清空）
static var _resolved_value_cache: Dictionary = {}
static var _resolved_value_previous: Dictionary = {}
static var _resolved_value_count: int = 0
static var _prefetch_task_id: int = -1
const RESOLVED_CACHE_MAX_ENTRIES: int = 2048

## 清空路径分段缓存与双代原始值查表缓存
static func _clear_lookup_caches() -> void:
	_path_cache.clear()
	_resolved_value_cache.clear()
	_resolved_value_previous.clear()
	_resolved_value_count = 0

const EVENT_ALL_TABLES_READY: String = "config.all_tables_ready"
const EXT_JSON: String = ".json"
const EXT_KDAT: String = ".kdat"
const PATH_CONFIG_BUNDLE: String = "res://config/config.kdat"

## 必需配置表清单（分层规范：infrastructure.* / domains.* / frontend.* / items.*）。
## 分层目录规则：
##   config/infrastructure/<name>.json -> 表名 "infrastructure.<name>"
##   config/domains/<name>.json        -> 表名 "domains.<name>"
##   config/frontend/<name>.json       -> 表名 "frontend.<name>"
##   config/narratives/<name>.json     -> 表名 "narratives.<name>"
##   config/items/<name>.json          -> 表名 "items.<name>"（物品定义，装配入口自动发现）
##
## 维护约定（顺序约束）：必须先确认表文件已存在，再登记到此清单；
## 登记不存在的表会让 TC-CFG-04（必需配置表零缺失）立即变红。
## 领域与配置表的归属映射见 config/infrastructure/domains.json（唯一事实来源）。
static var _required_tables: Array = [
	"infrastructure.event_categories",
	"infrastructure.log",
	"infrastructure.clock",
	"infrastructure.persistence",
	"infrastructure.admin",
	"infrastructure.domains",
	"infrastructure.contracts",
	"infrastructure.lifecycle",
	"infrastructure.errors_catalog",
	"infrastructure.event_bus_config",
	"infrastructure.release_policy",
	"infrastructure.version_manifest",
	"infrastructure.object_pool",
	"items.core",
	"frontend.ui",
	"frontend.views",
	"domains.account.core",
	"domains.attribute.core",
	"domains.bulletin_board_maintenance.core",
	"domains.cdkey_voucher.core",
	"domains.character_creation.core",
	"domains.chat_command.core",
	"domains.combat.mechanics",
	"domains.combat.damage_formulas",
	"domains.combat.buff_definitions",
	"domains.commission_quest.core",
	"domains.currency.core",
	"domains.deterministic.core",
	"domains.economy.core",
	"domains.elite.core",
	"domains.equipment.core",
	"domains.event_driven_audio.core",
	"domains.event_extractor.core",
	"domains.event_probability.core",
	"domains.feature_toggle_canary.core",
	"domains.gacha.core",
	"domains.game_settings.core",
	"domains.ground_loot.core",
	"domains.hardware_input.core",
	"domains.identity_disguise.core",
	"domains.inventory.core",
	"domains.item_attributes.core",
	"domains.item_namespace_registry.core",
	"domains.item_statistics.core",
	"domains.lattice.core",
	"domains.lifecycle.core",
	"domains.localization_i18n.core",
	"domains.magic_rules.core",
	"domains.magic_tiers.core",
	"domains.mail_system.core",
	"domains.matter_disposal.core",
	"domains.monster.core",
	"domains.narrative_orchestration.core",
	"domains.notification_red_dot.core",
	"domains.npc.core",
	"domains.organization_guild.core",
	"domains.potential.core",
	"domains.quality_tiers.core",
	"domains.quest.core",
	"domains.sovereignty.core",
	"domains.spatial_merchant.core",
	"domains.spatial_movement.core",
	"domains.starter_loadout.core",
	"domains.telemetry_account_lifecycle.core",
	"domains.trading.core",
	"domains.workshop.core",
	"domains.world.core",
	"domains.world_boss.core",
	"domains.world_gateway.core",
	"domains.world_state.core"
]

# ==============================================================================
# 二、加载与校验
# ==============================================================================

## 确保配置已加载（首次访问时惰性加载；重复调用零开销）
static func ensure_loaded() -> void:
	await_prefetch_if_running()
	if _loaded:
		return
	_tables.clear()
	_base_tables.clear()
	_base_tables_synced = false
	_active_mod_overlays.clear()
	_active_mod_layers.clear()
	_purged_prefixes.clear()
	_mod_i18n_by_locale.clear()
	_mod_i18n_version = 0
	_runtime_locale = ""
	var warnings: Array = []
	GameConfigLoader.load_all_tables_into(_tables, _scan_failures, warnings)
	_flush_loader_warnings(warnings)
	_loaded = true
	_clear_lookup_caches()
	_validate_required_tables()

## 若后台贪婪预热仍在执行，等待其原子汇入完成（保证热重载与全量访问零竞态）
static func await_prefetch_if_running() -> void:
	if _prefetch_task_id != -1:
		WorkerThreadPool.wait_for_task_completion(_prefetch_task_id)
		_prefetch_task_id = -1

## 贪婪后台并发预热：先同步加载 L0（<=5ms），再通过 WorkerThreadPool 并发预热其余尚未装载的配置表
static func prefetch_remaining_tables_async(on_completed: Callable = Callable()) -> void:
	ensure_l0_loaded_sync()
	await_prefetch_if_running()
	if not GameConfigLoader.resolve_config_bundle_path().is_empty():
		ensure_loaded()
		if on_completed.is_valid():
			on_completed.call(_tables.size())
		return
	_tables_mutex.lock()
	var missing_entries: Array[Dictionary] = GameConfigLoader.collect_missing_config_entries(_tables)
	_tables_mutex.unlock()
	if missing_entries.is_empty():
		_validate_required_tables()
		if on_completed.is_valid():
			on_completed.call(_tables.size())
		return
	var worker := func() -> void:
		GameConfigLoader.execute_greedy_prefetch_worker(
			missing_entries, _tables, _base_tables, _base_tables_synced, _tables_mutex, on_completed
		)
	_prefetch_task_id = WorkerThreadPool.add_task(worker, true, "GameConfigGreedyPrefetch")

## 必需表校验：缺失时输出警告（防止配置漏删/改名导致业务静默回退到代码默认值）
static func _validate_required_tables() -> void:
	var missing: Array = GameConfigLoader.collect_missing_required(_tables, _required_tables)
	if not missing.is_empty():
		ErrorReporter.emit_error(LogConstants.CHANNEL_GAME_CONFIG, "REQUIRED_TABLE_MISSING", SystemBaseMessages.format(SystemBaseMessages.MSG_GAME_CONFIG_REQUIRED_MISSING, {"tables": ", ".join(missing)}))

## 在 5.0ms 预算内同步加载 L0 核心基础配置表，建立最小可运行世界状态
static func ensure_l0_loaded_sync() -> int:
	var warnings: Array = []
	var loaded_count: int = GameConfigLoader.load_l0_entries_into(_tables, _scan_failures, warnings)
	_flush_loader_warnings(warnings)
	_base_tables.clear()
	_base_tables_synced = false
	_loaded = true
	_clear_lookup_caches()
	return loaded_count

## 借助双域储存并发工作池异步装载全部业务与文案配置表
static func load_via_storage_async(on_completed: Callable = Callable()) -> void:
	ensure_l0_loaded_sync()
	var on_table_loaded := func(entry: Variant, is_succeeded: bool, table_payload: Variant, _error_code: String) -> void:
		if is_succeeded and (table_payload is Dictionary):
			var table_name: String = str(entry.metadata.get("table_name", ""))
			if not table_name.is_empty():
				_tables_mutex.lock()
				_tables[table_name] = table_payload
				if _base_tables_synced:
					_base_tables[table_name] = (table_payload as Dictionary).duplicate(true)
				_tables_mutex.unlock()
	var on_done := func(_batch_id: String, total: int, _failed: int) -> void:
		_validate_required_tables()
		EventBusCore.get_instance().emit_domain_event(EVENT_ALL_TABLES_READY, {"category_key": "system", "total": total})
		if on_completed.is_valid():
			on_completed.call(total)
	if not GameConfigLoader.try_enqueue_async_config_batch(_tables, on_table_loaded, on_done):
		ensure_loaded()
		if on_completed.is_valid():
			on_completed.call(_tables.size())

## 加载报告：全部表名 / 缺失必需表 / 表总数（运维与调试用）
static func describe() -> Dictionary:
	ensure_loaded()
	return {
		"count": _tables.size(),
		"tables": _tables.keys(),
		"missing_required": GameConfigLoader.collect_missing_required(_tables, _required_tables)
	}

# ==============================================================================
# 三、热重载（构建 → 校验 → 原子交换）
# ==============================================================================

## 热重载版本计数（单调递增，供 ConfigReloadResult.version）
static var _reload_counter: int = 0

## 当前热重载版本只读访问（供各域静态缓存做版本比对自动失效重建，
## 与 reload_config 成功发布保持同源）
static func config_reload_version() -> int:
	return _reload_counter

## 扫描失败记录（JSON 解析失败或顶层非对象表在此登记，reload 据此拒绝发布）
static var _scan_failures: Array = []

## 将配置加载期累积的非阻断告警统一推送至引擎警告通道
static func _flush_loader_warnings(warnings: Array) -> void:
	for warning_message in warnings:
		push_warning(str(warning_message))

## 热重载：先构建新表快照，成功后原子交换；构建失败（含必需表缺失/坏配置）保留旧快照与版本。
## 返回 ConfigReloadResult：{ success, version, added, removed, changed, table_count [, error] }
## 命名注意：不可命名为 reload()——GDScript 内建 GDScript.reload() 会遮蔽同名静态方法
## （调用被解析到脚本资源重载并返回 Error，导致热重载永远不生效），故统一使用 reload_config()。
static func reload_config() -> Dictionary:
	await_prefetch_if_running()
	# 保留旧表快照引用：_tables 在 reload_config 成功交换前不被原地修改，无需先深拷贝全量表。
	var old_tables: Dictionary = _tables
	var was_loaded: bool = _loaded
	_scan_failures = []

	var built: Dictionary = {}
	var warnings: Array = []
	GameConfigLoader.load_all_tables_into(built, _scan_failures, warnings)
	_flush_loader_warnings(warnings)

	if not _scan_failures.is_empty():
		return {
			"success": false, "version": _reload_counter, "error_code": "BUILD_FAILED",
			"details": _scan_failures.duplicate(true), "added": [], "removed": [], "changed": [],
			"table_count": old_tables.size()
		}

	var missing: Array = GameConfigLoader.collect_missing_required(built, _required_tables)
	if not missing.is_empty():
		_tables = old_tables
		_loaded = was_loaded
		return {
			"success": false, "version": _reload_counter, "error_code": "MISSING_REQUIRED_TABLE",
			"details": missing, "added": [], "removed": [], "changed": [],
			"table_count": old_tables.size()
		}

	if built.is_empty() and not old_tables.is_empty():
		_loaded = was_loaded
		return {
			"success": false, "version": _reload_counter, "error_code": "BUILD_FAILED",
			"added": [], "removed": [], "changed": [],
			"table_count": old_tables.size()
		}

	var snapshot_differences: Dictionary = GameConfigLoader.diff_table_snapshots(old_tables, built)
	_reload_counter += 1
	_loaded = true
	if _active_mod_layers.is_empty():
		_base_tables.clear()
		_base_tables_synced = false
		_tables = built
		_active_mod_overlays.clear()
		_purged_prefixes.clear()
	else:
		_base_tables = built.duplicate(true)
		_base_tables_synced = true
		var rebuild_result := GameConfigOverlayHelper.rebuild_tables_from_active_layers(
			_base_tables, _active_mod_layers, _purged_prefixes, _active_mod_overlays
		)
		_tables = rebuild_result["tables"]
	_clear_lookup_caches()
	EventBusCore.get_instance().emit_domain_event("config.security_reloaded", {"category_key": "system", "version": _reload_counter, "changed": snapshot_differences["changed"]})
	return {
		"success": true,
		"version": _reload_counter,
		"added": snapshot_differences["added"],
		"removed": snapshot_differences["removed"],
		"changed": snapshot_differences["changed"],
		"table_count": _tables.size()
	}

## 查询是否存在激活状态的模组运行时配置覆盖层
static func has_active_mod_overlay() -> bool:
	return not _active_mod_overlays.is_empty()

## 获取当前激活的模组覆盖层来源包 ID 列表
static func get_active_mod_overlay_packs() -> Array[String]:
	return _active_mod_overlays.duplicate()

## 确保基础配置快照已从当前表深拷贝同步，供 MOD 叠层回退与重放使用
static func _ensure_base_tables_synced() -> void:
	if _base_tables_synced:
		return
	if not _tables.is_empty():
		_base_tables = _tables.duplicate(true)
		_base_tables_synced = true

## 返回基础配置表快照副本（不受已激活模组运行时覆盖层影响）
static func get_base_tables_snapshot() -> Dictionary:
	ensure_loaded()
	_ensure_base_tables_synced()
	return _base_tables.duplicate(true)

## 按表名获取不受运行时模组覆盖影响的纯净基础表深拷贝（必要时 JIT 从磁盘装入基础快照）
static func get_base_table_copy(table_name: String) -> Dictionary:
	ensure_loaded()
	var resolved_name: String = ConfigRouterEngine.resolve_table_name(table_name)
	if not _base_tables_synced and _active_mod_layers.is_empty():
		_ensure_table_loaded_jit_with_base(resolved_name)
		var direct_entry: Variant = _tables.get(resolved_name, {})
		return (direct_entry as Dictionary).duplicate(true) if (direct_entry is Dictionary) else {}
	_ensure_base_tables_synced()
	if not _base_tables.has(resolved_name):
		var loaded_from_disk: Dictionary = {}
		GameConfigLoader.ensure_table_loaded_jit(resolved_name, loaded_from_disk, _scan_failures)
		if loaded_from_disk.has(resolved_name) and loaded_from_disk[resolved_name] is Dictionary:
			_base_tables[resolved_name] = (loaded_from_disk[resolved_name] as Dictionary).duplicate(true)
	var base_entry: Variant = _base_tables.get(resolved_name, {})
	return (base_entry as Dictionary).duplicate(true) if (base_entry is Dictionary) else {}

## 应用有序模组层栈（每项含 pack_ids/pack_id、overlay_tables、purged_table_prefixes），原子重放构建最终表快照
static func apply_mod_overlay_stack(layers: Array) -> Dictionary:
	ensure_loaded()
	_ensure_base_tables_synced()
	_active_mod_layers.clear()
	for raw_layer in layers:
		var normalized_layer := GameConfigOverlayHelper.normalize_raw_layer_record(raw_layer)
		if not normalized_layer.is_empty():
			_active_mod_layers.append(normalized_layer)
	_reload_counter += 1
	var rebuild_result := GameConfigOverlayHelper.rebuild_tables_from_active_layers(
		_base_tables, _active_mod_layers, _purged_prefixes, _active_mod_overlays
	)
	_tables = rebuild_result["tables"]
	var overlaid_table_names: Array[String] = rebuild_result["overlaid_table_names"]
	_clear_lookup_caches()
	EventBusCore.get_instance().emit_domain_event("config.mod_overlay_applied", {
		"category_key": "system",
		"version": _reload_counter,
		"pack_ids": _active_mod_overlays.duplicate(),
		"tables": overlaid_table_names
	})
	return {
		"success": true,
		"version": _reload_counter,
		"pack_ids": _active_mod_overlays.duplicate(),
		"overlaid_tables": overlaid_table_names
	}

## 追加单层模组运行时配置覆盖并按全量活跃层重算最终表快照（非破坏性叠层）
static func push_mod_overlay_layer(
	pack_id: String,
	overlay_tables: Dictionary,
	purged_table_prefixes: Array = []
) -> Dictionary:
	ensure_loaded()
	_ensure_base_tables_synced()
	_active_mod_layers.append(GameConfigOverlayHelper.normalize_layer_entry(overlay_tables, [pack_id], purged_table_prefixes))
	_reload_counter += 1
	var rebuild_result := GameConfigOverlayHelper.rebuild_tables_from_active_layers(
		_base_tables, _active_mod_layers, _purged_prefixes, _active_mod_overlays
	)
	_tables = rebuild_result["tables"]
	var overlaid_table_names: Array[String] = rebuild_result["overlaid_table_names"]
	_clear_lookup_caches()
	EventBusCore.get_instance().emit_domain_event("config.mod_overlay_applied", {
		"category_key": "system",
		"version": _reload_counter,
		"pack_ids": _active_mod_overlays.duplicate(),
		"tables": overlaid_table_names
	})
	return {
		"success": true,
		"version": _reload_counter,
		"pack_ids": _active_mod_overlays.duplicate(),
		"overlaid_tables": overlaid_table_names
	}

## 应用模组运行时配置覆盖层（仅变更内存表快照并递增热重载版本，不改写磁盘 JSON）
static func apply_mod_overlay_tables(
	overlay_tables: Dictionary,
	applied_pack_identifiers: Array = [],
	purged_table_prefixes: Array = []
) -> Dictionary:
	ensure_loaded()
	_ensure_base_tables_synced()

	# 以单层覆盖替换当前活跃 MOD 层栈并重放构建表快照
	_active_mod_layers.clear()
	_active_mod_layers.append(GameConfigOverlayHelper.normalize_layer_entry(overlay_tables, applied_pack_identifiers, purged_table_prefixes))
	_reload_counter += 1
	var rebuild_result := GameConfigOverlayHelper.rebuild_tables_from_active_layers(
		_base_tables, _active_mod_layers, _purged_prefixes, _active_mod_overlays
	)
	_tables = rebuild_result["tables"]
	var overlaid_table_names: Array[String] = rebuild_result["overlaid_table_names"]
	_clear_lookup_caches()

	# 广播配置覆盖生效事件供各域失效静态缓存
	EventBusCore.get_instance().emit_domain_event("config.mod_overlay_applied", {
		"category_key": "system",
		"version": _reload_counter,
		"pack_ids": _active_mod_overlays.duplicate(),
		"tables": overlaid_table_names
	})
	return {
		"success": true,
		"version": _reload_counter,
		"pack_ids": _active_mod_overlays.duplicate(),
		"overlaid_tables": overlaid_table_names
	}

## 清空模组运行时覆盖层并原子还原至基础配置快照
static func clear_mod_overlay_tables() -> Dictionary:
	ensure_loaded()
	if _active_mod_overlays.is_empty() and _active_mod_layers.is_empty() and _purged_prefixes.is_empty():
		return {
			"success": true,
			"had_overlay": false,
			"version": _reload_counter
		}

	# 还原纯净基础表快照并清空 MOD 叠层及多语言词条覆盖
	if _base_tables_synced and not _base_tables.is_empty():
		_tables = _base_tables.duplicate(true)
	var cleared_packs: Array[String] = _active_mod_overlays.duplicate()
	_active_mod_overlays.clear()
	_active_mod_layers.clear()
	_purged_prefixes.clear()
	_reload_counter += 1
	_mod_i18n_by_locale.clear()
	_mod_i18n_version += 1
	_clear_lookup_caches()

	# 广播覆盖清除事件以驱动下游重建配置视图
	EventBusCore.get_instance().emit_domain_event("config.mod_overlay_cleared", {
		"category_key": "system",
		"version": _reload_counter,
		"cleared_packs": cleared_packs
	})
	return {
		"success": true,
		"had_overlay": true,
		"version": _reload_counter,
		"cleared_packs": cleared_packs
	}

## 单子表靶向热重载（零污染、单子表原子替换）
static func reload_subtable(subtable_name: String) -> Dictionary:
	var resolved: String = ConfigRouterEngine.resolve_table_name(subtable_name)
	var load_result: Dictionary = GameConfigLoader.load_single_subtable_json(resolved)
	if not bool(load_result.get("success", false)):
		return load_result

	_tables[resolved] = load_result.get("data", {})
	if _base_tables_synced:
		_base_tables[resolved] = (_tables[resolved] as Dictionary).duplicate(true)
	_reload_counter += 1
	_clear_lookup_caches()

	EventBusCore.get_instance().emit_domain_event("config.subtable_reloaded", {
		"category_key": "system",
		"subtable": resolved,
		"version": _reload_counter
	})

	return {
		"success": true,
		"subtable": resolved,
		"version": _reload_counter
	}

## 写入当前启用模组包的合并多语言词条层（按标准化 locale 分桶隔离存储，与基础表解耦）
static func set_mod_i18n_dictionaries(by_locale: Dictionary) -> void:
	_mod_i18n_by_locale.clear()
	for raw_locale in by_locale.keys():
		GameConfigOverlayHelper.register_mod_i18n_locale(_mod_i18n_by_locale, raw_locale, by_locale[raw_locale])
	_mod_i18n_version += 1

## 清空模组多语言词条覆盖层并返回是否确实清除了非空词典
static func clear_mod_i18n_dictionaries() -> bool:
	var had_entries := not _mod_i18n_by_locale.is_empty()
	_mod_i18n_by_locale.clear()
	if had_entries:
		_mod_i18n_version += 1
	return had_entries

## 只读获取当前激活的模组多语言分桶字典（深拷贝防调用方污染）
static func get_mod_i18n_dictionaries() -> Dictionary:
	return _mod_i18n_by_locale.duplicate(true)

## 获取模组多语言覆盖层单调递增版本号（供 UITextResolver 执行 O(1) 脏检查同步）
static func get_mod_i18n_version() -> int:
	return _mod_i18n_version

## 设置当前运行时生效语言代码（供热切换管线同步至基础设施层）
static func set_runtime_locale(locale_code: String) -> void:
	var normalized_locale := locale_code.strip_edges()
	if not normalized_locale.is_empty():
		_runtime_locale = normalized_locale

## 获取当前运行时生效语言代码（优先运行时切换值，回退 domains.localization_i18n.core 配置）
static func get_runtime_locale() -> String:
	if not _runtime_locale.is_empty():
		return _runtime_locale
	return get_string("domains.localization_i18n", "defaults/current_locale", "zh_CN")

## 获取回退基准语言代码
static func get_fallback_locale() -> String:
	return get_string("domains.localization_i18n", "defaults/fallback_locale", "en_US")

## 按单一语言代码查询 MOD 覆写词条或内置 i18n.<locale> 表中的模板文本
static func _lookup_single_locale_i18n(locale_code: String, localization_key: String) -> String:
	var base_table: Variant = get_table("i18n." + locale_code, {})
	return GameConfigOverlayHelper.lookup_single_locale_i18n(_mod_i18n_by_locale, locale_code, localization_key, base_table)

## 检索多语言原始文本模板（优先级：当前语言 MOD 覆写 -> 当前语言内置词典 -> 回退语言 MOD 覆写 -> 回退语言内置词典）
static func lookup_i18n_template(localization_key: String, locale_override: String = "") -> String:
	var normalized_key := localization_key.replace("/", ".")
	if normalized_key.is_empty():
		return ""
	var target_locale := locale_override.strip_edges()
	if target_locale.is_empty():
		target_locale = get_runtime_locale()
	var resolved_template := _lookup_single_locale_i18n(target_locale, normalized_key)
	if not resolved_template.is_empty():
		return resolved_template
	var fallback_locale := get_fallback_locale()
	if fallback_locale != target_locale:
		resolved_template = _lookup_single_locale_i18n(fallback_locale, normalized_key)
		if not resolved_template.is_empty():
			return resolved_template
	return ""

## 多语言键查表并使用 TemplateFormatter 执行 {param_name} 命名占位符插值
static func resolve_i18n_text(
	localization_key: String,
	parameter_map: Dictionary = {},
	fallback_text: String = "",
	locale_override: String = ""
) -> String:
	var template_text := lookup_i18n_template(localization_key, locale_override)
	if template_text.is_empty():
		template_text = fallback_text if not fallback_text.is_empty() else localization_key
	return TemplateFormatter.format(template_text, parameter_map)

# ==============================================================================
# 四、泛用取值与类型化取值
# ==============================================================================

## 查询全量配置表是否已完成初始化加载
static func is_loaded() -> bool:
	return _loaded

## 返回全部已加载表名（用于调试 / 前端遍历）
static func get_table_names() -> Array:
	ensure_loaded()
	return _tables.keys()

## 按需 JIT 加载单张未入表配置，并在基础快照已同步时同步备份原始表
static func _ensure_table_loaded_jit_with_base(target_table: String) -> void:
	if _tables.has(target_table) or GameConfigOverlayHelper.is_table_purged(_purged_prefixes, target_table):
		return
	GameConfigLoader.ensure_table_loaded_jit(target_table, _tables, _scan_failures)
	if _tables.has(target_table) and _base_tables_synced and not _base_tables.has(target_table):
		var loaded_table: Variant = _tables[target_table]
		if loaded_table is Dictionary:
			_base_tables[target_table] = (loaded_table as Dictionary).duplicate(true)

## 返回整张配置表（path 为空即取表根）
static func get_table(table_name: String, default: Variant = {}) -> Variant:
	ensure_loaded()
	var target_table := ConfigRouterEngine.resolve_table_name(table_name)
	_ensure_table_loaded_jit_with_base(target_table)
	return _tables.get(target_table, default)

## 判定指定配置表是否存在且可加载
static func has_table(table_name: String) -> bool:
	ensure_loaded()
	var target_table := ConfigRouterEngine.resolve_table_name(table_name)
	_ensure_table_loaded_jit_with_base(target_table)
	return _tables.has(target_table)

## 将上一代双代缓存命中的键晋升到当前活跃代缓存桶并返回命中状态
static func _promote_previous_cache_hit(
	table_name: String,
	path: String,
	active_bucket_variant: Variant
) -> Array:
	var previous_bucket_variant: Variant = _resolved_value_previous.get(table_name, null)
	if not (previous_bucket_variant is Dictionary):
		return [false, null]
	var previous_bucket: Dictionary = previous_bucket_variant
	if not previous_bucket.has(path):
		return [false, null]
	var promoted_value: Variant = previous_bucket[path]
	var active_bucket: Dictionary = active_bucket_variant if active_bucket_variant is Dictionary else {}
	if active_bucket_variant == null:
		_resolved_value_cache[table_name] = active_bucket
	active_bucket[path] = promoted_value
	_resolved_value_count += 1
	return [true, promoted_value]

## 解析「表名 + 分级路径」原始值：查双代缓存 -> 路由主表/子表遍历 -> 写回双代缓存
static func _resolve_raw_value(table_name: String, path: String) -> Variant:
	var table_cache_variant: Variant = null
	# 1. 快路径：先查当前代原始值缓存，未命中再尝试从上一代缓存晋升
	if _loaded:
		table_cache_variant = _resolved_value_cache.get(table_name, null)
		if table_cache_variant != null:
			var cached_bucket: Dictionary = table_cache_variant
			if cached_bucket.has(path):
				return cached_bucket[path]
		var promoted_hit: Array = _promote_previous_cache_hit(table_name, path, table_cache_variant)
		if bool(promoted_hit[0]):
			return promoted_hit[1]
	else:
		ensure_loaded()
	# 2. 缓存未命中：路由主目标表，若为空则回退遍历域内分片子表
	var resolved_value: Variant = null
	var path_parts := _split_path(path)
	var target_table: String = ConfigRouterEngine.resolve_target_table(table_name, path)
	_ensure_table_loaded_jit_with_base(target_table)
	var raw_value: Variant = GameConfigLoader.traverse_table_path(_tables.get(target_table, {}), path_parts)
	if raw_value != null:
		resolved_value = raw_value
	else:
		var subtables: Array = ConfigRouterEngine.get_subtables_for_domain(table_name)
		var empty_table: Dictionary = {}
		for subtable_entry in subtables:
			var subtable_name := String(subtable_entry)
			if subtable_name == target_table:
				continue
			_ensure_table_loaded_jit_with_base(subtable_name)
			var subtable_value: Variant = GameConfigLoader.traverse_table_path(_tables.get(subtable_name, empty_table), path_parts)
			if subtable_value != null:
				resolved_value = subtable_value
				break
	# 3. 超过阈值时双代轮转并写回缓存（含未命中 null 负缓存）
	if _resolved_value_count >= RESOLVED_CACHE_MAX_ENTRIES:
		_resolved_value_previous = _resolved_value_cache
		_resolved_value_cache = {}
		_resolved_value_count = 0
		table_cache_variant = null
	var write_bucket: Dictionary
	if table_cache_variant is Dictionary:
		write_bucket = table_cache_variant
	elif _resolved_value_cache.has(table_name):
		write_bucket = _resolved_value_cache[table_name]
	else:
		write_bucket = {}
		_resolved_value_cache[table_name] = write_bucket
	if not write_bucket.has(path):
		_resolved_value_count += 1
	write_bucket[path] = resolved_value
	return resolved_value

## 判断「表 + 多级路径」是否存在
static func has(table_name: String, path: String) -> bool:
	return _resolve_raw_value(table_name, path) != null

## 泛用取值：任意类型，未命中或类型不符时返回 default（不抛错）
static func get_value(table_name: String, path: String, default: Variant = null) -> Variant:
	var raw_value: Variant = _resolve_raw_value(table_name, path)
	return raw_value if raw_value != null else default

## 类型化取值（带数值/字符串宽松转换与默认值回退，未命中一律回退 default）
static func get_string(table_name: String, path: String, default: String = "") -> String:
	var raw_value: Variant = get_value(table_name, path, default)
	if raw_value is String:
		return raw_value
	if raw_value is int or raw_value is float or raw_value is bool:
		return str(raw_value)
	return default

## 读取配置表指定路径的整型数值
static func get_int(table_name: String, path: String, default: int = 0) -> int:
	var raw_value: Variant = get_value(table_name, path, default)
	if raw_value is int:
		return raw_value
	if raw_value is float:
		return int(raw_value)
	if raw_value is String and (raw_value as String).is_valid_int():
		return (raw_value as String).to_int()
	return default

## 读取配置表指定路径的浮点数值
static func get_float(table_name: String, path: String, default: float = 0.0) -> float:
	var raw_value: Variant = get_value(table_name, path, default)
	if raw_value is float or raw_value is int:
		return float(raw_value)
	if raw_value is String and (raw_value as String).is_valid_float():
		return (raw_value as String).to_float()
	return default

## 读取配置表指定路径的布尔值
static func get_bool(table_name: String, path: String, is_default_enabled: bool = false) -> bool:
	var raw_value: Variant = get_value(table_name, path, is_default_enabled)
	return raw_value if raw_value is bool else is_default_enabled

## 读取配置表指定路径的字典结构
static func get_dict(table_name: String, path: String, default: Dictionary = {}) -> Dictionary:
	var raw_value: Variant = get_value(table_name, path, default)
	return raw_value if raw_value is Dictionary else default

## 读取配置表指定路径的数组列表
static func get_array(table_name: String, path: String, default: Array = []) -> Array:
	var raw_value: Variant = get_value(table_name, path, default)
	return raw_value if raw_value is Array else default

## 批量取值（热路径一次取参）。单次 ensure_loaded + 单次取表根，
## 逐路径复用 _split_path 分段缓存，与逐键 get_value(table, p, null) 逐位等价
## （含数组下标路径；缺失路径不含键、不抛错——调用方自带默认回退）。
static func get_many(table_name: String, paths: PackedStringArray) -> Dictionary:
	ensure_loaded()
	var collected_values: Dictionary = {}
	for path in paths:
		if path.is_empty():
			continue
		var raw_value: Variant = get_value(table_name, path, null)
		if raw_value != null:
			collected_values[path] = raw_value
	return collected_values

## 领域文案统一读取：表 = narratives.<domain_id>，未命中回退键名本身。
## 各领域 `_msg(key)` 私有助手一律一行委托到此（语义单点化，改动只需改这一处）；
## 键名为运行期变量，属动态键，不参与 TC-ARCH-06 的静态键校验（键清单由文案表维护）。
static func msg(domain_id: String, key: String) -> String:
	return get_string("narratives." + domain_id, key, key)

## 领域文案统一格式化读取：优先检查激活 MOD 与 i18n.<locale> 词典中的 narratives.<domain_id>.<key>，
## 未命中时回退表 narratives.<domain_id>，获取模板后经 TemplateFormatter 执行 {param} 填充。
static func msg_fmt(domain_id: String, key: String, parameters: Dictionary = {}, fallback: String = "") -> String:
	var i18n_key := "narratives." + domain_id + "." + key
	var template_text := lookup_i18n_template(i18n_key)
	if template_text.is_empty():
		var default_text := fallback if not fallback.is_empty() else key
		template_text = get_string("narratives." + domain_id, key, default_text)
	return TemplateFormatter.format(template_text, parameters)

# ==============================================================================
# 五、内部实现（路径解析 / 目录扫描 / 表加载）
# ==============================================================================

## 将 "/" 分隔的配置路径切分为分段数组并写入有界 FIFO 路径缓存
static func _split_path(path: String) -> PackedStringArray:
	if path.is_empty():
		return PackedStringArray()
	if _path_cache.has(path):
		return _path_cache[path]
	var parts := path.split("/")
	# 路径缓存有界 FIFO——动态文案键可无限增长，超限时仅淘汰最旧一条
	# （超限时淘汰最旧条目，对齐 BoundedResourceCache 语义，热重载仍整体清空）
	if _path_cache.size() >= PATH_CACHE_MAX_ENTRIES:
		var oldest: String = ""
		for cache_key in _path_cache:
			oldest = String(cache_key)
			break
		if not oldest.is_empty():
			_path_cache.erase(oldest)
	_path_cache[path] = parts
	return parts
