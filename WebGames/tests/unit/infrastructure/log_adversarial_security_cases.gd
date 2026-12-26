# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/log_adversarial_security_cases.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 承担 TC-RM-44 ~ TC-RM-47 对抗性安全边界用例，隔离日志加解密主测试套件体积
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试子集：日志加密防篡改、跨重启链续接、嵌套脱敏与损坏备份拒止
# ==============================================================================

## LogAdversarialSecurityCases：承担 TC-RM-44 ~ TC-RM-47 对抗性安全边界用例，隔离日志加解密主测试套件体积
class_name LogAdversarialSecurityCases
extends RefCounted

class _MockRingBuffer extends RefCounted:
	var records: Array = []
	## 压入一条测试日志记录供安全审计
	func push_record(contract_envelope: Dictionary) -> void:
		records.append(contract_envelope)

## 执行全部对抗性安全测试用例集
static func run_all_cases() -> Array:
	return [
		test_template_formatter_single_pass_and_encryption_fail_closed(),
		test_cross_restart_chain_and_rotation_isolation(),
		test_nested_redaction_and_unified_ring_buffer(),
		test_save_manager_rejects_corrupt_backup_restore()
	]

static func _cleanup_dir(directory_path: String) -> void:
	if not DirAccess.dir_exists_absolute(directory_path):
		return
	var entry_map := DirAccess.open(directory_path)
	if entry_map != null:
		for file_entry in entry_map.get_files():
			DirAccess.remove_absolute("%s/%s" % [directory_path, file_entry])
	DirAccess.remove_absolute(directory_path)

## TC-RM-44: TemplateFormatter 单趟非重入替换与加密日志 Fail-Closed 拒写明文断言
static func test_template_formatter_single_pass_and_encryption_fail_closed() -> Dictionary:
	var injected := TemplateFormatter.format("user={a} role={b}", {"a": "{b}", "b": "ADMIN"})
	var single_pass_passed := injected == "user={b} role=ADMIN"

	LogFileExporter.reset_for_test()
	var test_directory := "user://test_enc_fail_closed_tc44"
	_cleanup_dir(test_directory)
	var previous_key := OS.get_environment(LogConstants.ENC_DEFAULT_SEAL_ENV)
	OS.set_environment(LogConstants.ENC_DEFAULT_SEAL_ENV, "")

	var config_payload := LogExportConfigDTO.new()
	config_payload.enabled = true
	config_payload.directory = test_directory
	config_payload.file_prefix = "fc_tc44"
	config_payload.min_level = LogConstants.LEVEL_LOWER_INFO
	config_payload.max_bytes = LogConstants.DEFAULT_MAX_LOG_BYTES
	config_payload.max_files = 2
	config_payload.encryption_enabled = true
	config_payload.hmac_chain_enabled = true
	LogFileExporter._config = config_payload
	LogFileExporter._config_version = GameConfig.config_reload_version()

	var record_entry := LogRecordDTO.new()
	record_entry.level = LogConstants.LEVEL_INFO
	record_entry.channel = LogConstants.CHANNEL_SYSTEM
	record_entry.message = "Must never leak in plaintext"
	var consume_passed := LogFileExporter.consume(record_entry)
	var main_file := "%s/fc_tc44%s" % [test_directory, LogConstants.LOG_FILE_EXTENSION]
	var fail_closed_passed := (not consume_passed) and (not FileAccess.file_exists(main_file))

	OS.set_environment(LogConstants.ENC_DEFAULT_SEAL_ENV, previous_key)
	_cleanup_dir(test_directory)
	LogFileExporter.reset_for_test()
	return {
		"test": "TC-RM-44: TemplateFormatter 单趟非重入与日志加密缺钥 Fail-Closed 拒写明文",
		"passed": single_pass_passed and fail_closed_passed
	}

## TC-RM-45: 跨进程重启哈希链续接、轮转新链独立性与空档/序号篡改拒止断言
static func test_cross_restart_chain_and_rotation_isolation() -> Dictionary:
	LogFileExporter.reset_for_test()
	LogQueryService.reset_for_test()
	var test_directory := "user://test_restart_chain_tc45"
	_cleanup_dir(test_directory)

	var key_32 := CryptoIntegrityLib.derive_key_32("kalar_restart_chain_key", LogConstants.ENC_DOMAIN_CONTEXT)
	var config_payload := LogExportConfigDTO.new()
	config_payload.enabled = true
	config_payload.directory = test_directory
	config_payload.file_prefix = "chain_tc45"
	config_payload.min_level = LogConstants.LEVEL_LOWER_INFO
	config_payload.max_bytes = LogConstants.DEFAULT_MAX_LOG_BYTES
	config_payload.max_files = 3
	config_payload.encryption_enabled = true
	config_payload.hmac_chain_enabled = true
	LogFileExporter._config = config_payload
	LogFileExporter._config_version = GameConfig.config_reload_version()
	LogFileExporter.set_encryption_key_for_test(key_32)

	var first_outcome := LogRecordDTO.new()
	first_outcome.level = LogConstants.LEVEL_INFO
	first_outcome.message = "Before restart event"
	LogFileExporter.consume(first_outcome)

	LogFileExporter.reset_for_test()
	LogFileExporter._config = config_payload
	LogFileExporter._config_version = GameConfig.config_reload_version()
	LogFileExporter.set_encryption_key_for_test(key_32)
	var second_outcome := LogRecordDTO.new()
	second_outcome.level = LogConstants.LEVEL_INFO
	second_outcome.message = "After restart event"
	LogFileExporter.consume(second_outcome)

	var main_file := "%s/chain_tc45%s" % [test_directory, LogConstants.LOG_FILE_EXTENSION]
	var verify_restart := LogQueryService.verify_encrypted_log_file(main_file, key_32)
	var restart_passed := bool(verify_restart.get("ok", false)) and int(verify_restart.get("verified_count", 0)) == 2

	config_payload.max_bytes = 220
	var third_outcome := LogRecordDTO.new()
	third_outcome.level = LogConstants.LEVEL_INFO
	third_outcome.message = "Post rotation independent chain event with sufficient length to roll over"
	LogFileExporter.consume(third_outcome)
	var verify_post_rotation := LogQueryService.verify_encrypted_log_file(main_file, key_32)
	var rotation_passed := bool(verify_post_rotation.get("ok", false))

	var empty_file := "%s/empty_tc45%s" % [test_directory, LogConstants.LOG_FILE_EXTENSION]
	var local_entry := FileAccess.open(empty_file, FileAccess.WRITE)
	if local_entry != null:
		local_entry.store_string("\n")
		local_entry.close()
	var verify_empty := LogQueryService.verify_encrypted_log_file(empty_file, key_32)
	var empty_rejected := (not bool(verify_empty.get("ok", true))) and str(verify_empty.get("error_code", "")) == LogConstants.LOG_ERR_TRUNCATED_EMPTY

	_cleanup_dir(test_directory)
	LogFileExporter.reset_for_test()
	LogQueryService.reset_for_test()
	return {
		"test": "TC-RM-45: 跨重启日志哈希链续接、轮转独立性与空档拒止断言",
		"passed": restart_passed and rotation_passed and empty_rejected
	}

## TC-RM-46: 嵌套容器敏感键整键丢弃与 UnifiedLoggerService 环形缓冲脱敏断言
static func test_nested_redaction_and_unified_ring_buffer() -> Dictionary:
	RedactionRule.reset_state()
	LogRingBuffer.reset_state()

	var nested_in := {"password": {"raw": "TopSecretNested123"}, "safe": "ok"}
	var nested_outcome := RedactionRule.apply(nested_in)
	var nested_mapping: Dictionary = nested_outcome.get("dict", {})
	var nested_passed := (not nested_mapping.has("password")) and str(nested_mapping.get("safe", "")) == "ok"

	var extension_ring := _MockRingBuffer.new()
	var logger := UnifiedLoggerService.new()
	logger.set_mute_console(true)
	logger.set_ring_buffer(extension_ring)
	logger.log_event("SYS_BOOT_OK", "auth_test", UnifiedLoggerService.Severity.INFO, {
		"token": "RING_BUF_SECRET_9999",
		"password": "DropFromRing!"
	})
	var extension_ring_passed := false
	if extension_ring.records.size() == 1:
		var contract_envelope: Dictionary = extension_ring.records[0]
		var context_mapping: Dictionary = contract_envelope.get("context", {})
		var dumped := str(context_mapping)
		extension_ring_passed = (not dumped.contains("RING_BUF_SECRET")) and (not context_mapping.has("password"))

	var default_logger := UnifiedLoggerService.new()
	default_logger.set_mute_console(true)
	default_logger.log_event("SYS_BOOT_OK", "auth_test", UnifiedLoggerService.Severity.INFO, {
		"token": "RING_BUF_SECRET_8888",
		"password": "DropFromDefaultRing!"
	})
	var recs := LogRingBuffer.query(0, [], ["auth_test"])
	var ring_passed := false
	if recs.size() > 0:
		var last_record: StructuredLogRecord = recs[recs.size() - 1]
		var dumped_default := str(last_record.context)
		ring_passed = (not dumped_default.contains("RING_BUF_SECRET")) and (not last_record.context.has("password"))

	LogRingBuffer.reset_state()
	return {
		"test": "TC-RM-46: RedactionRule 嵌套容器整键阻断与 UnifiedLoggerService 环形缓冲脱敏",
		"passed": nested_passed and extension_ring_passed and ring_passed
	}

## TC-RM-47: SaveManager 拒止损坏 .bak 覆盖完好正档断言
static func test_save_manager_rejects_corrupt_backup_restore() -> Dictionary:
	var slot := "test_corrupt_bak_guard_tc47"
	var file_path := SaveManager._save_dir() + slot + SaveManager._save_extension()
	var backup_path := file_path + SaveManager._backup_suffix()
	for path_entry in [file_path, backup_path]:
		if FileAccess.file_exists(path_entry):
			DirAccess.remove_absolute(path_entry)

	var first_state := SaveManager.save_game(slot, {"data": {"round": 101}})
	var second_state := SaveManager.save_game(slot, {"data": {"round": 202}})
	var setup_passed := bool(first_state.get("success", false)) and bool(second_state.get("success", false)) and FileAccess.file_exists(backup_path)

	var local_entry := FileAccess.open(backup_path, FileAccess.WRITE)
	if local_entry != null:
		local_entry.store_string(JSON.stringify({"format_version": "1.0.0", "data_json": "{\"round\":999}", "signature_sha256": "0".repeat(64)}))
		local_entry.close()

	var rest_outcome := SaveManager.restore_backup(slot)
	var rejected := not bool(rest_outcome.get("success", true))
	var reload_primary := SaveManager.load_game(slot)
	var primary_intact := bool(reload_primary.get("success", false)) and int(reload_primary.get("data", {}).get("round", 0)) == 202

	for next_path_entry in [file_path, backup_path]:
		if FileAccess.file_exists(next_path_entry):
			DirAccess.remove_absolute(next_path_entry)
	return {
		"test": "TC-RM-47: SaveManager.restore_backup 拒止签名失配 .bak 覆盖正档断言",
		"passed": setup_passed and rejected and primary_intact
	}
