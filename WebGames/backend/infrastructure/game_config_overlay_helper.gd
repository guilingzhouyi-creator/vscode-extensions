# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · MOD 运行时配置叠层与多语言辅助器)
# 文件路径: res://backend/infrastructure/game_config_overlay_helper.gd
# 架构定位: Configuration Runtime Overlay & i18n Bucket Helper
# 依赖与触发: 上游: GameConfig | 下游: 无外部业务依赖 | 配置: 运行时 MOD 叠层快照
# 职责说明: 承担 GameConfig 的 MOD 层栈归一化、清除前缀、全量活跃层重放构建以及 MOD 多语言分桶查询，控制主配置类体积。
# 退出语义与设计依据: 无状态静态辅助类；设计依据: 单一职责拆分与 ELOC 预算控制契约
# ==============================================================================

## GameConfigOverlayHelper：MOD 运行时配置叠层与多语言分桶辅助器
class_name GameConfigOverlayHelper
extends RefCounted

## 从待重构配置表中擦除所有命中 purged_prefix 前缀的子表键
static func erase_prefixed_tables(rebuilt_tables: Dictionary, purged_prefix: String) -> void:
	if purged_prefix.is_empty():
		return
	var matched_keys: Array[String] = []
	for candidate_key in rebuilt_tables.keys():
		var table_key_name := String(candidate_key)
		if table_key_name.begins_with(purged_prefix):
			matched_keys.append(table_key_name)
	for matched_key in matched_keys:
		rebuilt_tables.erase(matched_key)

## 判断给定表名是否已被激活 MOD 层的清除前缀列表屏蔽
static func is_table_purged(purged_prefixes: Array[String], table_name: String) -> bool:
	for purged_prefix in purged_prefixes:
		if not purged_prefix.is_empty() and table_name.begins_with(purged_prefix):
			return true
	return false

## 标准化单条 MOD 配置层描述（去重包 ID、前缀列表与深拷贝覆盖表）
static func normalize_layer_entry(
	overlay_tables: Dictionary,
	applied_pack_identifiers: Array,
	purged_table_prefixes: Array
) -> Dictionary:
	var normalized_packs: Array[String] = []
	for raw_pack_id in applied_pack_identifiers:
		var clean_id := String(raw_pack_id).strip_edges()
		if not clean_id.is_empty() and not normalized_packs.has(clean_id):
			normalized_packs.append(clean_id)
	var normalized_prefixes: Array[String] = []
	for raw_prefix in purged_table_prefixes:
		var clean_prefix := String(raw_prefix)
		if not clean_prefix.is_empty() and not normalized_prefixes.has(clean_prefix):
			normalized_prefixes.append(clean_prefix)
	return {
		"pack_ids": normalized_packs,
		"overlay_tables": overlay_tables.duplicate(true),
		"purged_table_prefixes": normalized_prefixes
	}

## 将单层 MOD 声明的清除前缀登记到全局清单并从重构表集合中移除
static func apply_layer_purged_prefixes(
	rebuilt_tables: Dictionary,
	purged_prefixes: Array[String],
	layer_prefixes: Variant
) -> void:
	if not (layer_prefixes is Array):
		return
	for raw_prefix in (layer_prefixes as Array):
		var prefix_text := String(raw_prefix)
		if prefix_text.is_empty():
			continue
		if not purged_prefixes.has(prefix_text):
			purged_prefixes.append(prefix_text)
		erase_prefixed_tables(rebuilt_tables, prefix_text)

## 将单层 MOD 的覆盖表逐一深拷贝覆写进重构表集合并记录受影响表名
static func apply_layer_overlay_tables(
	rebuilt_tables: Dictionary,
	layer_tables: Variant,
	overlaid_table_names: Array[String]
) -> void:
	if not (layer_tables is Dictionary):
		return
	# 单层 MOD 重建属于低频冷路径，提前在循环外一次深拷贝整层表字典以避免循环内瞬态分配 (ADV-PRF-002)
	var cloned_tables: Dictionary = (layer_tables as Dictionary).duplicate(true)
	for raw_table_key in cloned_tables.keys():
		var overlay_table_name := String(raw_table_key)
		var table_content: Variant = cloned_tables[raw_table_key]
		if table_content is Dictionary:
			rebuilt_tables[overlay_table_name] = table_content
			if not overlaid_table_names.has(overlay_table_name):
				overlaid_table_names.append(overlay_table_name)

## 将单层 MOD 的来源包 ID 去重追加到活跃覆盖包列表
static func append_layer_pack_ids(active_mod_overlays: Array[String], layer_packs: Variant) -> void:
	if not (layer_packs is Array):
		return
	for raw_pack_id in (layer_packs as Array):
		var clean_id := String(raw_pack_id).strip_edges()
		if not clean_id.is_empty() and not active_mod_overlays.has(clean_id):
			active_mod_overlays.append(clean_id)

## 从纯净基础快照出发，按序重放全部活跃 MOD 层的清除前缀与覆盖表
static func rebuild_tables_from_active_layers(
	base_tables: Dictionary,
	active_mod_layers: Array[Dictionary],
	purged_prefixes: Array[String],
	active_mod_overlays: Array[String]
) -> Dictionary:
	var rebuilt_tables: Dictionary = base_tables.duplicate(true)
	purged_prefixes.clear()
	active_mod_overlays.clear()
	var overlaid_table_names: Array[String] = []
	for layer_entry in active_mod_layers:
		apply_layer_purged_prefixes(rebuilt_tables, purged_prefixes, layer_entry.get("purged_table_prefixes"))
		apply_layer_overlay_tables(rebuilt_tables, layer_entry.get("overlay_tables"), overlaid_table_names)
		append_layer_pack_ids(active_mod_overlays, layer_entry.get("pack_ids"))
	return {
		"tables": rebuilt_tables,
		"overlaid_table_names": overlaid_table_names
	}

## 解析并归一化外部传入的原始 MOD 层字典记录
static func normalize_raw_layer_record(raw_layer: Variant) -> Dictionary:
	if not (raw_layer is Dictionary):
		return {}
	var layer_record: Dictionary = raw_layer
	var raw_packs: Array = []
	if layer_record.get("pack_ids") is Array:
		raw_packs = layer_record["pack_ids"] as Array
	else:
		var single_pack := String(layer_record.get("pack_id", "")).strip_edges()
		if not single_pack.is_empty():
			raw_packs.append(single_pack)
	var overlay_variant: Variant = layer_record.get("overlay_tables")
	var purge_variant: Variant = layer_record.get("purged_table_prefixes")
	var overlay_map: Dictionary = (overlay_variant as Dictionary) if (overlay_variant is Dictionary) else {}
	var purge_list: Array = (purge_variant as Array) if (purge_variant is Array) else []
	return normalize_layer_entry(overlay_map, raw_packs, purge_list)

## 登记单个语言分桶的 MOD 多语言词条字典副本
static func register_mod_i18n_locale(
	mod_i18n_by_locale: Dictionary,
	raw_locale: Variant,
	entries: Variant
) -> void:
	var locale_key := String(raw_locale).strip_edges()
	if locale_key.is_empty() or not (entries is Dictionary):
		return
	var locale_table := entries as Dictionary
	if not locale_table.is_empty():
		mod_i18n_by_locale[locale_key] = locale_table.duplicate(true)

## 按单一语言代码查询 MOD 覆写词条或内置 i18n.<locale> 表中的模板文本
static func lookup_single_locale_i18n(
	mod_i18n_by_locale: Dictionary,
	locale_code: String,
	localization_key: String,
	fallback_table_variant: Variant
) -> String:
	if locale_code.is_empty() or localization_key.is_empty():
		return ""
	if mod_i18n_by_locale.has(locale_code):
		var mod_bucket: Dictionary = mod_i18n_by_locale[locale_code]
		if mod_bucket.has(localization_key):
			return str(mod_bucket[localization_key])
		var slash_variant := localization_key.replace(".", "/")
		if slash_variant != localization_key and mod_bucket.has(slash_variant):
			return str(mod_bucket[slash_variant])
	if fallback_table_variant is Dictionary:
		var locale_table := fallback_table_variant as Dictionary
		if locale_table.has(localization_key):
			return str(locale_table[localization_key])
	return ""
