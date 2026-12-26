# ==============================================================================
# 模块归属: 业务领域层 (Domains · 剧情、任务与社交集群 (Narrative & Social))
# 文件路径: res://backend/domains/narrative_orchestration/tier3_content_record_parser.gd
# 架构定位: Domain Component / Tier 3 Content Record Scanner & Dict Merge Helper
# 依赖与触发: 上游: Tier3ContentOverrideLoader, Tier3ItemSkillOverrideApplier,
# Tier3RulesWorldOverrideApplier | 下游: ModPackageDiscoverySolver
# 职责说明: 负责解析模组根目录或 .kmod 压缩包内 Tier 3 content/ 与顶层 JSON 差分记录，归一化覆盖策略并提供字典深度合并辅助能力。
# 退出语义与设计依据: 业务领域第一性原理与非破坏性运行时覆盖契约
# ==============================================================================

## Tier3ContentRecordParser：Tier 3 差分记录扫描解析与字典合并助手
class_name Tier3ContentRecordParser
extends RefCounted

const MODE_MERGE: String = "MERGE"
const MODE_REPLACE_ENTRY: String = "REPLACE_ENTRY"
const MODE_TOTAL_PURGE: String = "TOTAL_PURGE"

## 将覆写模式字符串严格规约为规范三态策略
static func normalize_override_mode(raw_mode: String) -> String:
	var normalized := raw_mode.strip_edges().to_upper()
	if normalized == MODE_REPLACE_ENTRY:
		return MODE_REPLACE_ENTRY
	if normalized == MODE_TOTAL_PURGE:
		return MODE_TOTAL_PURGE
	return MODE_MERGE

## 从模组条目提取磁盘根路径
static func extract_package_root(package_entry: Variant) -> String:
	if package_entry is String:
		return String(package_entry).strip_edges()
	if package_entry is Dictionary:
		return String((package_entry as Dictionary).get("root_path", "")).strip_edges()
	if package_entry is Object and package_entry.get("root_path") != null:
		return String(package_entry.get("root_path")).strip_edges()
	return ""

## 从模组条目提取规范 pack_id
static func extract_pack_identifier(package_entry: Variant) -> String:
	if package_entry is Dictionary:
		return String((package_entry as Dictionary).get("pack_id", "")).strip_edges()
	if package_entry is Object and package_entry.get("pack_id") != null:
		return String(package_entry.get("pack_id")).strip_edges()
	return ""

## 收集单个目录型模组或 .kmod 归档内的有效差分记录
static func collect_content_records(package_root: String) -> Array[Dictionary]:
	if package_root.ends_with(".kmod"):
		return _collect_kmod_content_records(package_root)
	return _collect_directory_content_records(package_root)

## 将模组内相对路径映射为标准化 Tier 3 内容分类域名
static func classify_relative_content_path(relative_path: String) -> String:
	var normalized := relative_path.replace("\\", "/").strip_edges().to_lower()
	if normalized == "items.json" or normalized.begins_with("content/items/"):
		return "items"
	if normalized == "skills.json" or normalized.begins_with("content/skills/"):
		return "skills"
	if normalized == "game_rules.json" or normalized.begins_with("content/rules/"):
		return "rules"
	if normalized == "world.json" or normalized.begins_with("content/world/"):
		return "world"
	if normalized.begins_with("content/entities/"):
		return "entities"
	if normalized.begins_with("content/quests/"):
		return "quests"
	if normalized.begins_with("content/events/"):
		return "events"
	if normalized.begins_with("content/narratives/"):
		return "narratives"
	if normalized.begins_with("content/copywriting/"):
		return "copywriting"
	if normalized == "races_catalog.json" or normalized.begins_with("content/races/"):
		return "races"
	if normalized.begins_with("cutscenes/"):
		return "cutscenes"
	return ""

## 扫描目录型模组的顶层 JSON 与 content/cutscenes 子目录记录
static func _collect_directory_content_records(package_root: String) -> Array[Dictionary]:
	var collected: Array[Dictionary] = []
	var top_level_files: Array[String] = ["items.json", "skills.json", "game_rules.json", "world.json", "races_catalog.json"]
	for top_filename in top_level_files:
		var top_file_path := package_root.path_join(top_filename)
		if FileAccess.file_exists(top_file_path):
			_append_json_file_record(collected, top_filename, top_file_path)

	var subpaths: Array[String] = []
	for subdir_name in ["content", "cutscenes"]:
		var scan_directory := package_root.path_join(subdir_name)
		if DirAccess.dir_exists_absolute(scan_directory):
			subpaths.clear()
			_scan_json_relative_paths(scan_directory, subdir_name, subpaths)
			subpaths.sort()
			for rel_path in subpaths:
				_append_json_file_record(collected, rel_path, package_root.path_join(rel_path))
	return collected

## 递归扫描指定目录下所有 .json 文件的相对路径
static func _scan_json_relative_paths(directory_path: String, relative_prefix: String, collected_paths: Array[String]) -> void:
	var entries: Dictionary = ModPackageDiscoverySolver.collect_directory_entries(directory_path)
	for subdirectory_variant in entries.get("dirs", []):
		var subdirectory_name := str(subdirectory_variant)
		_scan_json_relative_paths(directory_path.path_join(subdirectory_name), relative_prefix + "/" + subdirectory_name, collected_paths)
	for file_variant in entries.get("files", []):
		var file_name := str(file_variant)
		if file_name.ends_with(".json"):
			collected_paths.append(relative_prefix + "/" + file_name)

## 读取并解析单个 JSON 差分文件并追加到记录列表
static func _append_json_file_record(target_records: Array[Dictionary], relative_path: String, full_path: String) -> void:
	var category := classify_relative_content_path(relative_path)
	if category.is_empty():
		return
	var file_handle := FileAccess.open(full_path, FileAccess.READ)
	if file_handle == null:
		return
	var parsed: Variant = JSON.parse_string(file_handle.get_as_text())
	if parsed is Dictionary:
		target_records.append({
			"category": category,
			"relative_path": relative_path,
			"payload": parsed
		})

## 从 .kmod 归档读取并排序所有 Tier 3 内容差分记录
static func _collect_kmod_content_records(kmod_path: String) -> Array[Dictionary]:
	var collected: Array[Dictionary] = []
	var mod_data := ModPackageArchiveReader.read_kmod_kdat_dict(kmod_path, ModPackageArchiveReader.KMOD_DATA_FILENAME)
	if mod_data.is_empty():
		return collected
	var raw_records: Variant = mod_data.get("content_records", [])
	if not (raw_records is Array):
		return collected
	for entry in (raw_records as Array):
		if not (entry is Dictionary):
			continue
		var record := entry as Dictionary
		var relative_path := String(record.get("relative_path", ""))
		var category := String(record.get("category", classify_relative_content_path(relative_path)))
		var payload_variant: Variant = record.get("payload")
		if not category.is_empty() and payload_variant is Dictionary:
			collected.append({
				"category": category,
				"relative_path": relative_path,
				"payload": payload_variant
			})
	collected.sort_custom(func(left_record: Dictionary, right_record: Dictionary) -> bool:
		return String(left_record.get("relative_path", "")) < String(right_record.get("relative_path", ""))
	)
	return collected

## 确保目标工作配置表存在（必要时加载纯净基础表深拷贝）并登记为已修改表
static func ensure_working_table(working_tables: Dictionary, touched_tables: Dictionary, table_name: String) -> Dictionary:
	if not working_tables.has(table_name):
		working_tables[table_name] = GameConfig.get_base_table_copy(table_name)
	touched_tables[table_name] = true
	return working_tables[table_name] as Dictionary

## 按覆盖策略将节段键值写入目标工作表
static func apply_dictionary_sections(
	source_map: Dictionary,
	section_keys: Array,
	target_table: Dictionary,
	override_mode: String
) -> bool:
	var changed := false
	for section_key_variant in section_keys:
		var section_key := String(section_key_variant)
		if not source_map.has(section_key):
			continue
		changed = true
		_assign_section_value(target_table, section_key, source_map[section_key], override_mode)
	return changed

## 按覆写模式向目标工作表节段写入或深合并载荷
static func _assign_section_value(target_table: Dictionary, section_key: String, section_payload: Variant, override_mode: String) -> void:
	if override_mode == MODE_MERGE and (section_payload is Dictionary) and (target_table.get(section_key) is Dictionary):
		deep_merge_dictionary(target_table[section_key] as Dictionary, section_payload as Dictionary)
	elif section_payload is Dictionary:
		target_table[section_key] = (section_payload as Dictionary).duplicate(true)
	elif section_payload is Array:
		target_table[section_key] = (section_payload as Array).duplicate(true)
	else:
		target_table[section_key] = section_payload

## 对嵌套字典执行原地深合并并在末端执行深拷贝
static func deep_merge_dictionary(target_table: Dictionary, patch_table: Dictionary) -> void:
	for raw_key in patch_table.keys():
		_merge_single_patch_entry(target_table, raw_key, patch_table[raw_key])

## 对单个覆写键值执行嵌套字典深合并或深拷贝赋值
static func _merge_single_patch_entry(target_table: Dictionary, raw_key: Variant, patch_value: Variant) -> void:
	if patch_value is Dictionary:
		if target_table.get(raw_key) is Dictionary:
			deep_merge_dictionary(target_table[raw_key] as Dictionary, patch_value as Dictionary)
		else:
			target_table[raw_key] = (patch_value as Dictionary).duplicate(true)
	elif patch_value is Array:
		target_table[raw_key] = (patch_value as Array).duplicate(true)
	else:
		target_table[raw_key] = patch_value
