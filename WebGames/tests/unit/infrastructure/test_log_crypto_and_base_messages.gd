# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_log_crypto_and_base_messages.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 验证 Encrypt-then-MAC 密封解封、篡改检测、加盐摘要、消息内联洗净与基础文本库解耦（TC-RM-40 ~ TC-RM-43）
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：日志加密信封、内联脱敏、纯计算库与标准英文基础文本库
# ==============================================================================

## TestLogCryptoAndBaseMessages：验证 Encrypt-then-MAC 密封解封、篡改检测、加盐摘要、消息内联洗净与基础文本库解耦（TC-RM-40 ~
class_name TestLogCryptoAndBaseMessages extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_crypto_integrity_lib_encrypt_and_tamper_reject())
	results.append(test_encrypted_log_export_query_and_chain_verify())
	results.append(test_redaction_inline_scrub_and_salted_hash())
	results.append(test_base_messages_and_statistics_lib_separation())
	results.append_array(LogAdversarialSecurityCases.run_all_cases())

	var all_passed: bool = true
	for case_outcome in results:
		if not bool(case_outcome.get("passed", false)):
			all_passed = false
			break
	return {
		"domain": "日志安全加密、脱敏清洗与基础英文文本库",
		"all_passed": all_passed,
		"results": results
	}

## TC-RM-40: CryptoIntegrityLib Encrypt-then-MAC 加解密与篡改拒止断言
static func test_crypto_integrity_lib_encrypt_and_tamper_reject() -> Dictionary:
	var key_32 := CryptoIntegrityLib.derive_key_32("kalar_synthetic_material_v1", LogConstants.ENC_DOMAIN_CONTEXT)
	var key_passed := key_32.size() == LogConstants.AES_KEY_SIZE
	var plain := JSON.stringify({"sequence": 7, "level": "INFO", "message": "Encrypted payload check"})
	var environment := CryptoIntegrityLib.seal_log_record_envelope(plain, 7, key_32, LogConstants.CHAIN_GENESIS_HASH)
	var environment_passed := CryptoIntegrityLib.is_encrypted_envelope(environment)

	var opened := CryptoIntegrityLib.open_log_record_envelope(environment, key_32, true)
	var opened_data: Dictionary = opened.get("data", {})
	var open_passed: bool = bool(opened.get("ok", false)) and int(opened_data.get("sequence", 0)) == 7

	# 篡改 MAC 签名，必须返回 MAC_MISMATCH 拒止
	var tampered := environment.duplicate(true)
	tampered[LogConstants.ENC_KEY_MAC] = "0".repeat(LogConstants.SHA256_HEX_LEN)
	var tamper_outcome := CryptoIntegrityLib.open_log_record_envelope(tampered, key_32, true)
	var tamper_rejected := (not bool(tamper_outcome.get("ok", true))) and str(tamper_outcome.get("error_code", "")) == "MAC_MISMATCH"

	var ct_eq_passed := CryptoIntegrityLib.constant_time_equals("abc123", "abc123") and not CryptoIntegrityLib.constant_time_equals("abc123", "abc124")
	return {
		"test": "TC-RM-40: CryptoIntegrityLib Encrypt-then-MAC 加解密与篡改拒止断言",
		"passed": key_passed and environment_passed and open_passed and tamper_rejected and ct_eq_passed,
		"detail": "open_ok=%s, tamper_rejected=%s" % [str(open_passed), str(tamper_rejected)]
	}

## TC-RM-41: 加密日志落盘、哈希链校验与零明文落盘回归断言
static func test_encrypted_log_export_query_and_chain_verify() -> Dictionary:
	LogFileExporter.reset_for_test()
	LogQueryService.reset_for_test()
	var test_directory := "user://test_encrypted_logs_tc41"
	_cleanup_dir(test_directory)

	var key_32 := CryptoIntegrityLib.derive_key_32("kalar_chain_test_key", LogConstants.ENC_DOMAIN_CONTEXT)
	var config_payload := LogExportConfigDTO.new()
	config_payload.enabled = true
	config_payload.directory = test_directory
	config_payload.file_prefix = "enc_tc41"
	config_payload.min_level = LogConstants.LEVEL_LOWER_INFO
	config_payload.max_bytes = LogConstants.DEFAULT_MAX_LOG_BYTES
	config_payload.max_files = 2
	config_payload.encryption_enabled = true
	config_payload.hmac_chain_enabled = true
	LogFileExporter._config = config_payload
	LogFileExporter._config_version = GameConfig.config_reload_version()
	LogFileExporter.set_encryption_key_for_test(key_32)
	LogQueryService.set_decryption_key_for_test(key_32)

	for slot_index in range(2):
		var record_entry := LogRecordDTO.new()
		record_entry.level = LogConstants.LEVEL_INFO
		record_entry.channel = LogConstants.CHANNEL_SYSTEM
		record_entry.message = "Confidential event %d" % slot_index
		LogFileExporter.consume(record_entry)

	var main_file := "%s/enc_tc41%s" % [test_directory, LogConstants.LOG_FILE_EXTENSION]
	var verify_passed := LogQueryService.verify_encrypted_log_file(main_file, key_32)
	var chain_valid := bool(verify_passed.get("ok", false)) and int(verify_passed.get("verified_count", 0)) == 2
	var no_plaintext_leak := not FileAccess.get_file_as_string(main_file).contains("Confidential event")

	_cleanup_dir(test_directory)
	LogFileExporter.reset_for_test()
	LogQueryService.reset_for_test()
	return {
		"test": "TC-RM-41: 加密日志落盘、哈希链校验与零明文落盘回归断言",
		"passed": chain_valid and no_plaintext_leak,
		"detail": "chain_valid=%s, no_plaintext_leak=%s" % [str(chain_valid), str(no_plaintext_leak)]
	}

static func _cleanup_dir(directory_path: String) -> void:
	if not DirAccess.dir_exists_absolute(directory_path):
		return
	var entry_map := DirAccess.open(directory_path)
	if entry_map != null:
		for file_entry in entry_map.get_files():
			DirAccess.remove_absolute("%s/%s" % [directory_path, file_entry])
	DirAccess.remove_absolute(directory_path)

## TC-RM-42: RedactionRule 消息正文内联敏感凭据二次清洗与加盐摘要断言
static func test_redaction_inline_scrub_and_salted_hash() -> Dictionary:
	RedactionRule.reset_state()
	var srec := StructuredLogRecord.new()
	srec.message = "Auth failed with password=SecretValue99 and Bearer syntheticTokenVal88"
	RedactionRule.apply_to_record(srec, {"detail": "token=InlineTok777"})

	var message_scrubbed := (not srec.message.contains("SecretValue99")) \
		and (not srec.message.contains("syntheticTokenVal88")) \
		and srec.redacted_keys.has(LogConstants.KEY_MESSAGE)
	var context_scrubbed := (not str(srec.context.get("detail", "")).contains("InlineTok777")) \
		and srec.redacted_keys.has("detail")

	var raw_id := "ACC_SALT_TEST_1"
	var salted_first := CryptoIntegrityLib.salted_hash_hex(raw_id, "salt_domain_a")
	var salted_second := CryptoIntegrityLib.salted_hash_hex(raw_id, "salt_domain_b")
	var salted_passed := salted_first.length() == LogConstants.SHA256_HEX_LEN and salted_first != raw_id.sha256_text() and salted_first != salted_second

	return {
		"test": "TC-RM-42: RedactionRule 消息正文内联洗净与加盐防彩虹表摘要断言",
		"passed": message_scrubbed and context_scrubbed and salted_passed,
		"detail": "msg_scrubbed=%s, ctx_scrubbed=%s, salted_ok=%s" % [str(message_scrubbed), str(context_scrubbed), str(salted_passed)]
	}

## TC-RM-43: SystemBaseMessages 英文基础库区分与 StatisticsMathLib 纯计算校验
static func test_base_messages_and_statistics_lib_separation() -> Dictionary:
	var base_message := SystemBaseMessages.format(SystemBaseMessages.MSG_POOL_HARD_LIMIT_ERR, {"pool_name": "EventPacketPool"})
	var base_passed := base_message == "ObjectPool[EventPacketPool] reached hard limit with overflow allocation forbidden."

	var config_resolved := SystemBaseMessages.resolve_event_or_base(
		"LOG_LIFECYCLE_SHUTDOWN_START",
		SystemBaseMessages.MSG_FALLBACK_EVENT,
		{"exit_reason": "user_quit"}
	)
	var config_passed := config_resolved.contains("user_quit") and not config_resolved.contains("{exit_reason}")

	var stats := StatisticsMathLib.compute_p50_p95([50, 10, 40, 20, 30])
	var stats_passed := int(stats.get("p50_ms", 0)) >= 30 and int(stats.get("p95_ms", 0)) == 50

	return {
		"test": "TC-RM-43: SystemBaseMessages 英文基础库与配置文案分离及纯统计库断言",
		"passed": base_passed and config_passed and stats_passed,
		"detail": "base_ok=%s, cfg_ok=%s, stats_ok=%s" % [str(base_passed), str(config_passed), str(stats_passed)]
	}
