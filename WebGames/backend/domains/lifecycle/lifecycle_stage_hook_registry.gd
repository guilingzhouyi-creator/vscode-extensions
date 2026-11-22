# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/lifecycle/lifecycle_stage_hook_registry.gd
# 架构定位: Generic Pipeline & Hook Registry Engine
# 依赖与触发: 上游: 领域业务流 | 下游: GameConfig, UnwiredSlotGuardSolver, SessionFlowContextDTO | 配置:
# config/infrastructure/lifecycle.json
# 职责说明: 纯配置驱动的生命周期十阶段调度与扩展 Hook 注册执行引擎，解耦跨域强依赖
# 退出语义与设计依据: 业务域第一性原理 / 分层解耦无头架构
# ==============================================================================

## LifecycleStageHookRegistry：Generic Pipeline & Hook Registry Engine
class_name LifecycleStageHookRegistry
extends RefCounted

static var _pre_hooks: Dictionary = {}
static var _post_hooks: Dictionary = {}
static var _config_version: int = -1
static var _stage_configs: Dictionary = {}
static var _stage_aliases: Dictionary = {}
static var _config_error: String = ""

## 使当前生命周期注册表缓存失效
static func invalidate_cache() -> void:
	_config_version = -1

## 清空当前生命周期注册的全部阶段钩子
static func clear_hooks() -> void:
	_pre_hooks.clear()
	_post_hooks.clear()

## 向指定生命周期阶段注册前置或后置回调钩子
static func register_hook(stage_identifier: String, callable: Callable, hook_type: String = "post") -> void:
	var normalized_stage_id := _normalize_stage_key(stage_identifier)
	if normalized_stage_id.is_empty():
		return
	if hook_type == "pre":
		_register_to_table(_pre_hooks, normalized_stage_id, callable)
	else:
		_register_to_table(_post_hooks, normalized_stage_id, callable)

## 向指定 Hook 表追加阶段回调
static func _register_to_table(hook_table: Dictionary, normalized_stage_id: String, callable: Callable) -> void:
	if not hook_table.has(normalized_stage_id):
		hook_table[normalized_stage_id] = []
	var hook_list: Array = hook_table[normalized_stage_id]
	hook_list.append(callable)

## 获取指定阶段注册的所有可执行回调钩子
static func get_hooks(stage_identifier: String, hook_type: String = "post") -> Array:
	var normalized_stage_id := _normalize_stage_key(stage_identifier)
	if normalized_stage_id.is_empty():
		return []
	var hook_table: Dictionary = _pre_hooks if hook_type == "pre" else _post_hooks
	if not hook_table.has(normalized_stage_id):
		return []
	return hook_table[normalized_stage_id]

## 执行指定阶段注册的全部钩子函数
static func execute_stage(stage_identifier: String, flow_context: SessionFlowContextDTO, payload: Dictionary = {}) -> Dictionary:
	if not _ensure_config_index():
		return {"success": false, "error_code": "INVALID_STAGE_CONFIG", "details": _config_error}
	var normalized_stage_id := _normalize_stage_key(stage_identifier)
	if normalized_stage_id.is_empty():
		return {"success": false, "error_code": "UNKNOWN_STAGE", "stage_key": stage_identifier}
	var stage_config: Dictionary = _stage_configs.get(normalized_stage_id, {})

	var required_slots := _extract_required_slots(stage_config)
	var guard_result := UnwiredSlotGuardSolver.validate_slots(payload, required_slots)
	if not bool(guard_result.get("valid", false)):
		var unwired_slot_name: String = str(guard_result.get("unwired_slot", ""))
		flow_context.mark_slot_unwired(unwired_slot_name)
		return {
			"success": false,
			"error_code": str(guard_result.get("error_code", "UNBOUND_SLOT")),
			"stage_key": normalized_stage_id,
			"unwired_slot": unwired_slot_name
		}

	_invoke_hook_list(_pre_hooks.get(normalized_stage_id, []), flow_context, payload)

	var stage_index: int = int(stage_config.get("stage_index", 0))
	flow_context.current_stage_index = stage_index
	_apply_payload_to_context(flow_context, payload)
	flow_context.stage_results[normalized_stage_id] = {"success": true, "stage_index": stage_index, "payload": payload}

	_invoke_hook_list(_post_hooks.get(normalized_stage_id, []), flow_context, payload)

	return {
		"success": true,
		"error_code": "",
		"stage_key": normalized_stage_id,
		"stage_index": stage_index,
		"context": flow_context.to_dto()
	}

## 顺序调用阶段注册的全部有效 Callable 钩子
static func _invoke_hook_list(hooks: Array, flow_context: SessionFlowContextDTO, payload: Dictionary) -> void:
	for hook in hooks:
		if hook is Callable:
			(hook as Callable).call(flow_context, payload)

## 将载荷中的标准会话字段增量同步至流转上下文
static func _apply_payload_to_context(flow_context: SessionFlowContextDTO, payload: Dictionary) -> void:
	if payload.has("session_token"):
		flow_context.session_token = str(payload.get("session_token", ""))
	if payload.has("account_id"):
		flow_context.account_id = str(payload.get("account_id", ""))
	if payload.has("username"):
		flow_context.username = str(payload.get("username", ""))
	if payload.has("slot_id"):
		flow_context.current_slot_id = str(payload.get("slot_id", ""))
	if payload.has("character_id"):
		flow_context.character_id = str(payload.get("character_id", ""))
	if payload.has("character_name"):
		flow_context.character_name = str(payload.get("character_name", ""))
	if payload.has("gender"):
		flow_context.gender = str(payload.get("gender", ""))
	if payload.has("race_id"):
		flow_context.race_id = str(payload.get("race_id", ""))
	if payload.has("world_id"):
		flow_context.current_world_id = str(payload.get("world_id", ""))
	if payload.has("game_mode"):
		flow_context.game_mode = int(payload.get("game_mode", 0))
	if payload.has("is_esc_menu_open"):
		flow_context.is_esc_menu_open = bool(payload.get("is_esc_menu_open", false))
	if payload.has("hud_snapshot"):
		flow_context.hud_snapshot = Dictionary(payload.get("hud_snapshot", {}))
	if payload.has("account_snapshot"):
		flow_context.account_snapshot = Dictionary(payload.get("account_snapshot", {}))

## 从阶段配置提取必选插槽键列表
static func _extract_required_slots(stage_config: Dictionary) -> Array[String]:
	var required_slots: Array[String] = []
	var raw_slots: Variant = stage_config.get("required_slots", [])
	if not raw_slots is Array:
		return required_slots
	for slot_entry in raw_slots:
		required_slots.append(String(slot_entry))
	return required_slots

## 校验阶段序号为正整数且在配置表中唯一
static func _validate_stage_index(stage_config: Dictionary, stage_key: String, seen_indices: Dictionary) -> int:
	var raw_stage_index: Variant = stage_config.get("stage_index", null)
	var stage_index_type: int = typeof(raw_stage_index)
	if (stage_index_type != TYPE_INT and stage_index_type != TYPE_FLOAT) \
		or float(raw_stage_index) <= 0.0 \
		or not is_equal_approx(float(raw_stage_index), floor(float(raw_stage_index))):
		_config_error = "INVALID_STAGE_INDEX:" + stage_key
		return -1
	var stage_index: int = int(raw_stage_index)
	if seen_indices.has(stage_index):
		_config_error = "DUPLICATE_STAGE_INDEX:" + str(stage_index)
		return -1
	seen_indices[stage_index] = true
	return stage_index

## 校验阶段配置的 required_slots 为非空无重复字符串数组
static func _validate_required_slots(stage_config: Dictionary, stage_key: String) -> Array[String]:
	var raw_slots: Variant = stage_config.get("required_slots", null)
	if not raw_slots is Array or raw_slots.is_empty():
		_config_error = "INVALID_REQUIRED_SLOTS:" + stage_key
		return []
	var required_slots: Array[String] = []
	var seen_slots: Dictionary = {}
	var is_valid: bool = true
	for raw_slot in (raw_slots as Array):
		if not raw_slot is String:
			_config_error = "INVALID_REQUIRED_SLOT:" + stage_key
			is_valid = false
			break
		var slot_key: String = String(raw_slot).strip_edges()
		if slot_key.is_empty() or seen_slots.has(slot_key):
			_config_error = "EMPTY_OR_DUPLICATE_REQUIRED_SLOT:" + stage_key
			is_valid = false
			break
		seen_slots[slot_key] = true
		required_slots.append(slot_key)
	if not is_valid:
		required_slots.clear()
	return required_slots

## 校验阶段别名数组并规范化为大写唯一键
static func _validate_stage_aliases(stage_config: Dictionary, stage_key: String) -> Array[String]:
	var raw_aliases: Variant = stage_config.get("aliases", [])
	if not raw_aliases is Array:
		_config_error = "INVALID_STAGE_ALIASES:" + stage_key
		return []
	var aliases: Array[String] = []
	var seen_aliases: Dictionary = {}
	var is_valid: bool = true
	for raw_alias in (raw_aliases as Array):
		if not raw_alias is String:
			_config_error = "INVALID_STAGE_ALIAS:" + stage_key
			is_valid = false
			break
		var alias_key: String = String(raw_alias).strip_edges().to_upper()
		if alias_key.is_empty() or seen_aliases.has(alias_key):
			_config_error = "EMPTY_OR_DUPLICATE_STAGE_ALIAS:" + stage_key
			is_valid = false
			break
		seen_aliases[alias_key] = true
		aliases.append(alias_key)
	if not is_valid:
		aliases.clear()
	return aliases

## 将单个阶段的别名映射写入全局别名索引表
static func _register_stage_aliases(stage_key: String, aliases: Array[String], next_aliases: Dictionary) -> bool:
	for alias in aliases:
		if next_aliases.has(alias):
			_config_error = "STAGE_ALIAS_COLLISION:" + alias
			return false
		next_aliases[alias] = stage_key
	return true

## 遍历全部阶段配置并建立别名冲突校验索引
static func _register_alias_mappings(next_configs: Dictionary, next_aliases: Dictionary) -> bool:
	for stage_key in next_configs:
		var stage_config: Dictionary = next_configs[stage_key]
		if not _register_stage_aliases(stage_key, stage_config["aliases"], next_aliases):
			return false
	return true

## 依据配置版本号按需重建生命周期阶段与别名索引缓存
static func _ensure_config_index() -> bool:
	var current_version: int = GameConfig.config_reload_version()
	if current_version == _config_version and not _stage_configs.is_empty():
		return true

	var pipeline_config: Dictionary = GameConfig.get_dict("infrastructure.lifecycle", "session_stage_pipeline", {})
	if pipeline_config.is_empty():
		_config_error = "EMPTY_STAGE_PIPELINE"
		return false

	var next_configs: Dictionary = {}
	var next_aliases: Dictionary = {}
	var seen_indices: Dictionary = {}
	for raw_stage_key in pipeline_config:
		var stage_key: String = String(raw_stage_key).strip_edges().to_upper()
		if stage_key.is_empty() or next_configs.has(stage_key):
			_config_error = "INVALID_OR_DUPLICATE_STAGE_KEY"
			return false
		var raw_stage_config: Variant = pipeline_config[raw_stage_key]
		if not raw_stage_config is Dictionary:
			_config_error = "STAGE_CONFIG_NOT_OBJECT:" + stage_key
			return false
		var stage_config: Dictionary = raw_stage_config

		var stage_index := _validate_stage_index(stage_config, stage_key, seen_indices)
		if stage_index < 0:
			return false

		var required_slots := _validate_required_slots(stage_config, stage_key)
		if not _config_error.is_empty():
			return false

		var aliases := _validate_stage_aliases(stage_config, stage_key)
		if not _config_error.is_empty():
			return false

		next_configs[stage_key] = {
			"stage_index": stage_index,
			"required_slots": required_slots,
			"aliases": aliases
		}
		next_aliases[stage_key] = stage_key

	if not _register_alias_mappings(next_configs, next_aliases):
		return false

	_stage_configs = next_configs
	_stage_aliases = next_aliases
	_config_version = current_version
	_config_error = ""
	return true

## 将外部阶段标识或别名规范化为标准大写阶段键
static func _normalize_stage_key(stage_identifier: String) -> String:
	var key := stage_identifier.strip_edges().to_upper()
	if key.is_empty() or not _ensure_config_index():
		return ""
	return String(_stage_aliases.get(key, ""))
