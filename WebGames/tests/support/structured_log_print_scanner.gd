# ==============================================================================
# 模块归属: 测试体系 (Tests · Test Infrastructure & Runners)
# 文件路径: res://tests/support/structured_log_print_scanner.gd
# 架构定位: Test Base Class & Execution Support Utility
# 依赖与触发: 触发方: test_runner, tests/**/*.gd | 下游: tests/reports/
# 职责说明: 扫描 res://backend 与 res://frontend 目录下 .gd 文件是否存在裸 print(/printerr(
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 卡拉尔世界引擎 (Kalar World Engine) - 测试辅助：
# print/printerr 零残留静态扫描器
# ==============================================================================

## StructuredLogPrintScanner：扫描 res://backend 与 res://frontend 目录下 .gd 文件是否存在裸 print(/pri
class_name StructuredLogPrintScanner
extends RefCounted

## 扫描指定目录并统计非结构化裸 print 违规
static func scan_roots(roots: Array[String]) -> Array[String]:
	var print_hits: Array[String] = []
	for root_path in roots:
		if DirAccess.open(root_path) != null:
			_scan_gd_files_for_print(root_path, print_hits)
	return print_hits

static func _is_printerr_sink_path(full_path: String) -> bool:
	return full_path == "res://backend/infrastructure/event_bus/event_bus_core.gd" \
		or full_path == "res://backend/infrastructure/logging/unified_logger_service.gd"

static func _is_ident_char(character: String) -> bool:
	return (character >= "a" and character <= "z") or (character >= "A" and character <= "Z") \
		or (character >= "0" and character <= "9") or character == "_" or character == "."

static func _contains_bare_log_call(line: String, call_prefix: String) -> bool:
	var match_index: int = line.find(call_prefix)
	while match_index != -1:
		var comment_index: int = line.find("#")
		if comment_index != -1 and comment_index < match_index:
			return false
		if match_index == 0 or not _is_ident_char(line.substr(match_index - 1, 1)):
			return true
		match_index = line.find(call_prefix, match_index + call_prefix.length())
	return false

static func _check_gd_file_for_print(full_path: String, _entry_name: String, out_hits: Array[String]) -> void:
	var file_handle := FileAccess.open(full_path, FileAccess.READ)
	if file_handle == null:
		return
	var allow_printerr: bool = _is_printerr_sink_path(full_path)
	var line_number := 0
	while not file_handle.eof_reached() and line_number < 100000:
		line_number += 1
		var line := file_handle.get_line().strip_edges()
		if line.begins_with("#") or line.is_empty():
			continue
		if _contains_bare_log_call(line, "print("):
			out_hits.append("%s:%d %s" % [full_path, line_number, line])
		elif not allow_printerr and _contains_bare_log_call(line, "printerr("):
			out_hits.append("%s:%d %s" % [full_path, line_number, line])
	file_handle.close()

static func _scan_gd_files_for_print(directory_path: String, out_hits: Array[String]) -> void:
	var directory_handle := DirAccess.open(directory_path)
	if directory_handle == null:
		return
	directory_handle.list_dir_begin()
	var entry_name := directory_handle.get_next()
	while not entry_name.is_empty():
		if entry_name == "." or entry_name == "..":
			entry_name = directory_handle.get_next()
			continue
		var full := "%s/%s" % [directory_path, entry_name]
		if directory_handle.current_is_dir():
			_scan_gd_files_for_print(full, out_hits)
		elif entry_name.ends_with(".gd"):
			_check_gd_file_for_print(full, entry_name, out_hits)
		entry_name = directory_handle.get_next()
	directory_handle.list_dir_end()
