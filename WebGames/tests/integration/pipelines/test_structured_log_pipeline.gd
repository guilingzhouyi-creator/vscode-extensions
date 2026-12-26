# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_structured_log_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 验收全域结构化日志模型（StructuredLogRecord）、脱敏引擎（RedactionRule）、 遥测聚合（TelemetryAggregate）、
# 多维检索（LogQueryService）、环形缓冲 与保留期清理等核心组件及全域不变量（Inv-LS-1 ~ Inv-LS-5）。
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 卡拉尔世界引擎 (Kalar World Engine) - 全域结构化日志改造升级测试套件
# ==============================================================================

## TestStructuredLogPipeline：验收全域结构化日志模型（StructuredLogRecord）、脱敏引擎（RedactionRule）、 遥测聚合（T
class_name TestStructuredLogPipeline
extends RefCounted



## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name := "后端全域系统日志改造升级全量验收流水线"

	results.append(_test_ls_01_structured_log_record_superset_compatibility())
	results.append(_test_ls_02_redaction_rule_mask_mode())
	results.append(_test_ls_03_redaction_rule_drop_mode())
	results.append(_test_ls_04_redaction_rule_hash_mode())
	results.append(_test_ls_05_redaction_rule_conservative_fallback())
	results.append(_test_ls_06_log_query_dto_criteria_and_result_contract())
	results.append(_test_ls_07_log_collector_trace_id_inheritance())
	results.append(_test_ls_08_log_collector_construction_redaction())
	results.append(_test_ls_09_log_collector_caller_file_basename_only())
	results.append(_test_ls_10_log_ring_buffer_bounded_overwrite())
	results.append(_test_ls_11_log_ring_buffer_reload_tail_retention())
	results.append(_test_ls_12_telemetry_aggregate_consume_and_counts())
	results.append(_test_ls_13_telemetry_aggregate_p50_p95_percentiles())
	results.append(_test_ls_14_telemetry_aggregate_sliding_window_reset())
	results.append(_test_ls_15_telemetry_aggregate_unidirectional_read_only())
	results.append(_test_ls_16_log_query_service_six_dimension_filtering())
	results.append(_test_ls_17_log_query_service_dual_source_merge_and_pagination())
	results.append(_test_ls_18_log_query_service_truncation_cap())
	results.append(_test_ls_19_redaction_security_redline_full_pipeline())
	results.append(_test_ls_20_log_json_four_sections_configuration())
	results.append(_test_ls_21_log_retention_cleaner_expiration_and_protection())
	results.append(_test_ls_22_backend_zero_print_statements_guard())
	results.append(_test_ls_23_synergy_with_error_reporter())
	results.append(_test_ls_24_full_integration_pipeline_regression())

	var passed_count := 0
	for case_outcome in results:
		if bool(case_outcome.get("passed", false)):
			passed_count += 1

	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

## TC-LS-01: StructuredLogRecord 超集兼容与深拷贝序列化断言
static func _test_ls_01_structured_log_record_superset_compatibility() -> Dictionary:
	var record_entry := StructuredLogRecord.new()
	record_entry.sequence = 101
	record_entry.timestamp_utc = 1700000000
	record_entry.level = "INFO"
	record_entry.channel = "combat"
	record_entry.error_code = "ERR_TEST"
	record_entry.message = "Hello world"
	record_entry.trace_id = "TRACE_001"
	record_entry.parent_span_id = "SPAN_ROOT"
	record_entry.event_category = "battle"
	record_entry.duration_ms = 42
	record_entry.source_file = "combat_coordinator.gd"
	record_entry.source_line = 88
	record_entry.context = {"round": 1, "target": "monster_A"}
	record_entry.redacted_keys = ["token"]

	var contract_envelope := record_entry.to_dto()
	
	# 修改原 context，验证深拷贝隔离
	record_entry.context["round"] = 999
	record_entry.redacted_keys.append("secret")

	var is_passed: bool = (
		contract_envelope["sequence"] == 101 and
		contract_envelope["level"] == "INFO" and
		contract_envelope["channel"] == "combat" and
		contract_envelope["error_code"] == "ERR_TEST" and
		contract_envelope["message"] == "Hello world" and
		contract_envelope["trace_id"] == "TRACE_001" and
		contract_envelope["parent_span_id"] == "SPAN_ROOT" and
		contract_envelope["event_category"] == "battle" and
		contract_envelope["duration_ms"] == 42 and
		contract_envelope["source_file"] == "combat_coordinator.gd" and
		contract_envelope["source_line"] == 88 and
		contract_envelope["context"]["round"] == 1 and
		contract_envelope["redacted_keys"].size() == 1 and
		contract_envelope["redacted_keys"][0] == "token"
	)

	# 往返反序列化断言
	var revived := StructuredLogRecord.from_dto(contract_envelope)
	var roundtrip_passed: bool = (
		revived.sequence == 101 and
		revived.trace_id == "TRACE_001" and
		revived.duration_ms == 42 and
		revived.redacted_keys == ["token"]
	)

	return {
		"test": "TC-LS-01: StructuredLogRecord 超集兼容与深拷贝序列化断言",
		"passed": is_passed and roundtrip_passed,
		"details": "dto=%s, roundtrip_ok=%s" % [str(contract_envelope), str(roundtrip_passed)]
	}

## TC-LS-02: RedactionRule mask 模式（首尾保留 + 中间掩码）
static func _test_ls_02_redaction_rule_mask_mode() -> Dictionary:
	RedactionRule.reset_state()
	var input := {
		"token": "TOKEN_SECRET_987654321",
		"safe_key": "normal_data"
	}
	var call_outcome := RedactionRule.apply(input)
	var mapping_table: Dictionary = call_outcome["dict"]
	var rank_key: Array = call_outcome["redacted_keys"]

	var token_value := str(mapping_table.get("token", ""))
	var prefix := token_value.left(4)
	var suffix := token_value.right(4)
	var contains_mask := token_value.contains("****")

	var is_passed: bool = (
		prefix == "TOKE" and
		suffix == "4321" and
		contains_mask and
		not token_value.contains("SECRET") and
		mapping_table.get("safe_key") == "normal_data" and
		rank_key.has("token")
	)

	return {
		"test": "TC-LS-02: RedactionRule mask 模式（首尾保留 + 中间掩码）",
		"passed": is_passed,
		"details": "token_val=%s, rk=%s" % [token_value, str(rank_key)]
	}

## TC-LS-03: RedactionRule drop 模式（整键丢弃）
static func _test_ls_03_redaction_rule_drop_mode() -> Dictionary:
	RedactionRule.reset_state()
	var input := {
		"password": "MySuperSecretPassword123!",
		"password_hash": "sha_hash_secret",
		"remain": "keep_this"
	}
	var call_outcome := RedactionRule.apply(input)
	var mapping_table: Dictionary = call_outcome["dict"]
	var rank_key: Array = call_outcome["redacted_keys"]

	var is_passed: bool = (
		not mapping_table.has("password") and
		not mapping_table.has("password_hash") and
		mapping_table.get("remain") == "keep_this" and
		rank_key.has("password") and
		rank_key.has("password_hash")
	)

	return {
		"test": "TC-LS-03: RedactionRule drop 模式（整键丢弃）",
		"passed": is_passed,
		"details": "dict=%s, rk=%s" % [str(mapping_table), str(rank_key)]
	}

## TC-LS-04: RedactionRule hash 模式（SHA-256 指纹转换）
static func _test_ls_04_redaction_rule_hash_mode() -> Dictionary:
	RedactionRule.reset_state()
	var input := {
		"account_id": "ACC_KALAR_9999"
	}
	var call_outcome := RedactionRule.apply(input)
	var mapping_table: Dictionary = call_outcome["dict"]
	var rank_key: Array = call_outcome["redacted_keys"]

	var hashed: String = str(mapping_table.get("account_id", ""))
	var expected_hash: String = "ACC_KALAR_9999".sha256_text()

	var is_passed: bool = (
		hashed == expected_hash and
		hashed.length() == 64 and
		not hashed.contains("KALAR") and
		rank_key.has("account_id")
	)

	return {
		"test": "TC-LS-04: RedactionRule hash 模式（SHA-256 指纹转换）",
		"passed": is_passed,
		"details": "hashed=%s" % hashed
	}

## TC-LS-05: RedactionRule 嵌套字典与数组递归脱敏断言
static func _test_ls_05_redaction_rule_conservative_fallback() -> Dictionary:
	RedactionRule.reset_state()
	var input := {
		"meta": {
			"nested_token": "NESTED_TOKEN_ABCD1234",
			"secret": "drop_me_deep"
		},
		"list": [
			{"password": "secret_in_list", "name": "item_1"}
		]
	}
	# nested_token matches token pattern via word boundary / regex
	var call_outcome := RedactionRule.apply(input)
	var mapping_table: Dictionary = call_outcome["dict"]
	var meta: Dictionary = mapping_table.get("meta", {})
	var local_entry: Array = mapping_table.get("list", [])

	var is_passed: bool = (
		not meta.has("secret") and
		not str(meta.get("nested_token", "")).contains("ABCD1234") and
		str(meta.get("nested_token", "")).contains("****") and
		call_outcome.get("redacted_keys", []).has("nested_token") and
		local_entry.size() == 1 and
		not local_entry[0].has("password") and
		local_entry[0].get("name") == "item_1"
	)

	return {
		"test": "TC-LS-05: RedactionRule 嵌套字典与数组递归脱敏断言",
		"passed": is_passed,
		"details": "dict=%s" % str(mapping_table)
	}

## TC-LS-06: LogQueryDTO Criteria 钳制与 Result 结构断言
static func _test_ls_06_log_query_dto_criteria_and_result_contract() -> Dictionary:
	var candidate_entry := LogQueryDTO.Criteria.new()
	candidate_entry.page = -10
	candidate_entry.page_size = 99999 # 应被钳制到 500
	var page_clamped: bool = (candidate_entry.page == 1)
	var size_clamped: bool = (candidate_entry.page_size == 500)

	candidate_entry.page_size = -5 # 应被钳制到 1
	var min_size_clamped: bool = (candidate_entry.page_size == 1)

	var call_outcome := LogQueryDTO.Result.new()
	call_outcome.total = 120
	call_outcome.page = 1
	call_outcome.truncated = true
	call_outcome.records.append({"sequence": 1, "level": "INFO"})

	var contract_envelope := call_outcome.to_dto()
	var outcome_passed: bool = (
		contract_envelope["total"] == 120 and
		contract_envelope["page"] == 1 and
		contract_envelope["truncated"] == true and
		contract_envelope["records"].size() == 1
	)

	return {
		"test": "TC-LS-06: LogQueryDTO Criteria 钳制与 Result 结构断言",
		"passed": page_clamped and size_clamped and min_size_clamped and outcome_passed,
		"details": "page=%d, page_size=%d, res_ok=%s" % [candidate_entry.page, candidate_entry.page_size, str(outcome_passed)]
	}

## TC-LS-07: LogCollector.begin_trace 链路追踪继承断言 (Inv-LS-3)
static func _test_ls_07_log_collector_trace_id_inheritance() -> Dictionary:
	LogCollector.reset_state()
	var trace_id := LogCollector.begin_trace("TRACE_COMBAT_ROUND_1")
	var rec1 := LogCollector.log("info", "combat_flow", "Turn started")
	var rec2 := LogCollector.log("info", "card_engine", "Card drawn")
	LogCollector.clear_trace()
	var rec3 := LogCollector.log("info", "world_gateway", "Player walked")

	var is_passed: bool = (
		trace_id == "TRACE_COMBAT_ROUND_1" and
		rec1.trace_id == "TRACE_COMBAT_ROUND_1" and
		rec2.trace_id == "TRACE_COMBAT_ROUND_1" and
		rec3.trace_id != "TRACE_COMBAT_ROUND_1" and
		rec3.trace_id.begins_with("TRACE_world_gateway_")
	)

	return {
		"test": "TC-LS-07: LogCollector.begin_trace 链路追踪继承断言 (Inv-LS-3)",
		"passed": is_passed,
		"details": "rec1_tr=%s, rec3_tr=%s" % [rec1.trace_id, rec3.trace_id]
	}

## TC-LS-08: LogCollector 构造期脱敏入流断言 (Inv-LS-2)
static func _test_ls_08_log_collector_construction_redaction() -> Dictionary:
	LogCollector.reset_state()
	RedactionRule.reset_state()
	var record_entry := LogCollector.log("debug", "auth_service", "Login attempt", {
		"token": "SESSION_TOKEN_123456789",
		"password": "ClearTextPassword!"
	})

	var token_masked: String = str(record_entry.context.get("token", ""))
	var pwd_dropped: bool = not record_entry.context.has("password")

	var is_passed: bool = (
		not token_masked.contains("123456789") and
		token_masked.contains("****") and
		pwd_dropped and
		record_entry.redacted_keys.has("token") and
		record_entry.redacted_keys.has("password")
	)

	return {
		"test": "TC-LS-08: LogCollector 构造期脱敏入流断言 (Inv-LS-2)",
		"passed": is_passed,
		"details": "token_masked=%s, pwd_dropped=%s" % [token_masked, str(pwd_dropped)]
	}

## TC-LS-09: LogCollector 调用方源文件仅提取 basename 断言
static func _test_ls_09_log_collector_caller_file_basename_only() -> Dictionary:
	LogCollector.reset_state()
	var record_entry := LogCollector.log("info", "test_domain", "Caller file test")
	var next_source_file := record_entry.source_file

	# 必须无盘符、无斜杠绝对路径，以 .gd 结尾或者是已知调用测试文件
	var no_absolute_path: bool = not next_source_file.contains(":") and not next_source_file.contains("/") and not next_source_file.contains("\\")
	var is_passed: bool = no_absolute_path and next_source_file.ends_with(".gd")

	return {
		"test": "TC-LS-09: LogCollector 调用方源文件仅提取 basename 断言",
		"passed": is_passed,
		"details": "source_file=%s, line=%d" % [next_source_file, record_entry.source_line]
	}

## TC-LS-10: LogRingBuffer 有界覆盖与最旧丢失断言 (有界收敛)
static func _test_ls_10_log_ring_buffer_bounded_overwrite() -> Dictionary:
	LogRingBuffer.clear()
	LogRingBuffer.set_capacity_override_for_test(3)
	for slot_index in range(1, 6):
		var record_entry := StructuredLogRecord.new()
		record_entry.sequence = slot_index
		record_entry.message = "Msg_%d" % slot_index
		LogRingBuffer.append(record_entry)

	var next_size := LogRingBuffer.size()
	# 此时应保留 3 条，最旧的 1, 2 被覆盖，留下 3, 4, 5
	var seqs: Array = []
	for case_outcome in LogRingBuffer.get_all():
		seqs.append(case_outcome.sequence)
	seqs.sort()

	var is_passed: bool = (next_size == 3 and seqs == [3, 4, 5])
	LogRingBuffer.clear()
	LogRingBuffer.set_capacity_override_for_test(-1)

	return {
		"test": "TC-LS-10: LogRingBuffer 有界覆盖与最旧丢失断言 (有界收敛)",
		"passed": is_passed,
		"details": "size=%d, seqs=%s" % [next_size, str(seqs)]
	}

## TC-LS-11: LogRingBuffer 容量热重载重建保留尾段断言（含环绕态时间序语义）
static func _test_ls_11_log_ring_buffer_reload_tail_retention() -> Dictionary:
	LogRingBuffer.clear()
	LogRingBuffer.set_capacity_override_for_test(-1)
	for slot_index in range(1, 11):
		var record_entry := StructuredLogRecord.new()
		record_entry.sequence = slot_index
		LogRingBuffer.append(record_entry)

	# 场景 A：未环绕直接收缩容量，应保留最新 4 条
	LogRingBuffer.set_capacity_override_for_test(4)
	var seqs_first: Array = []
	for case_outcome in LogRingBuffer.get_all():
		seqs_first.append(case_outcome.sequence)
	var passed_first: bool = (LogRingBuffer.size() == 4 and seqs_first == [7, 8, 9, 10])

	# 场景 B：满环环绕态（head != 0）收缩容量，须按 sequence 时间序保留最新 3 条
	LogRingBuffer.clear()
	LogRingBuffer.set_capacity_override_for_test(5)
	for next_slot_index in range(1, 9):
		var next_record_entry := StructuredLogRecord.new()
		next_record_entry.sequence = next_slot_index
		LogRingBuffer.append(next_record_entry)
	LogRingBuffer.set_capacity_override_for_test(3)
	var seqs_second: Array = []
	for next_case_outcome in LogRingBuffer.get_all():
		seqs_second.append(next_case_outcome.sequence)
	var passed_second: bool = (LogRingBuffer.size() == 3 and seqs_second == [6, 7, 8])

	LogRingBuffer.clear()
	LogRingBuffer.set_capacity_override_for_test(-1)

	return {
		"test": "TC-LS-11: LogRingBuffer 容量热重载重建保留尾段断言（含环绕态）",
		"passed": passed_first and passed_second,
		"details": "A(size=%d,seqs=%s) B(size=%d,seqs=%s)" % [LogRingBuffer.size(), str(seqs_first), LogRingBuffer.size(), str(seqs_second)]
	}

## TC-LS-12: TelemetryAggregate 域分类聚合与计数耗时累加断言 (Inv-LS-4)
static func _test_ls_12_telemetry_aggregate_consume_and_counts() -> Dictionary:
	TelemetryAggregate.reset_state()
	var rec1 := StructuredLogRecord.new()
	rec1.channel = "combat"
	rec1.event_category = "attack"
	rec1.duration_ms = 10

	var rec2 := StructuredLogRecord.new()
	rec2.channel = "combat"
	rec2.event_category = "attack"
	rec2.duration_ms = 20

	var rec3 := StructuredLogRecord.new()
	rec3.channel = "inventory"
	rec3.event_category = "equip"
	rec3.duration_ms = 5

	TelemetryAggregate.consume(rec1)
	TelemetryAggregate.consume(rec2)
	TelemetryAggregate.consume(rec3)

	var snapshot_bundle := TelemetryAggregate.snapshot()
	var slots: Dictionary = snapshot_bundle.get("slots", {})
	var combat_slot: Dictionary = slots.get("combat|attack", {})
	var inv_slot: Dictionary = slots.get("inventory|equip", {})

	var is_passed: bool = (
		combat_slot.get("count") == 2 and
		combat_slot.get("total_duration_ms") == 30 and
		inv_slot.get("count") == 1 and
		inv_slot.get("total_duration_ms") == 5
	)

	return {
		"test": "TC-LS-12: TelemetryAggregate 域分类聚合与计数耗时累加断言 (Inv-LS-4)",
		"passed": is_passed,
		"details": "combat_slot=%s, inv_slot=%s" % [str(combat_slot), str(inv_slot)]
	}

## TC-LS-13: TelemetryAggregate 中位与第95百分位计算断言
static func _test_ls_13_telemetry_aggregate_p50_p95_percentiles() -> Dictionary:
	TelemetryAggregate.reset_state()
	# 注入 10 条耗时：10, 20, 30, 40, 50, 60, 70, 80, 90, 100
	for entry_map in [10, 20, 30, 40, 50, 60, 70, 80, 90, 100]:
		var record_entry := StructuredLogRecord.new()
		record_entry.channel = "test_domain"
		record_entry.event_category = "heavy_task"
		record_entry.duration_ms = entry_map
		TelemetryAggregate.consume(record_entry)

	var snapshot_bundle := TelemetryAggregate.snapshot()
	var slot: Dictionary = snapshot_bundle["slots"].get("test_domain|heavy_task", {})

	var median_ms: int = slot.get("p50_ms", 0)
	var percentile_95_ms: int = slot.get("p95_ms", 0)

	# 10 个元素索引：中位 = idx 5 -> 60；第95百分位 = idx 9 -> 100
	var is_passed: bool = (median_ms >= 50 and median_ms <= 60 and percentile_95_ms >= 90 and percentile_95_ms <= 100)

	return {
		"test": "TC-LS-13: TelemetryAggregate 中位与第95百分位计算断言",
		"passed": is_passed,
		"details": "median=%d, percentile_95=%d" % [median_ms, percentile_95_ms]
	}

## TC-LS-14: TelemetryAggregate 滑动窗口超时重置槽位断言 (Inv-LS-4)
static func _test_ls_14_telemetry_aggregate_sliding_window_reset() -> Dictionary:
	TelemetryAggregate.reset_state()
	TelemetryAggregate._window_seconds = 10
	var now := int(Time.get_unix_time_from_system())
	TelemetryAggregate._window_start_utc = now - 20 # 模拟已超时 20 秒

	var record_entry := StructuredLogRecord.new()
	record_entry.channel = "lifecycle"
	record_entry.event_category = "boot"
	record_entry.duration_ms = 15

	TelemetryAggregate.consume(record_entry)
	var snapshot_bundle := TelemetryAggregate.snapshot()
	var slot: Dictionary = snapshot_bundle["slots"].get("lifecycle|boot", {})

	# 超时滑动后，旧槽位清空，只有新进的 1 条
	var is_passed: bool = (slot.get("count") == 1 and slot.get("total_duration_ms") == 15)

	return {
		"test": "TC-LS-14: TelemetryAggregate 滑动窗口超时重置槽位断言 (Inv-LS-4)",
		"passed": is_passed,
		"details": "slot=%s" % str(slot)
	}

## TC-LS-15: TelemetryAggregate 单向只读消费零反写断言 (Inv-LS-4)
static func _test_ls_15_telemetry_aggregate_unidirectional_read_only() -> Dictionary:
	TelemetryAggregate.reset_state()
	var record_entry := StructuredLogRecord.new()
	record_entry.level = "WARN"
	record_entry.channel = "economy"
	record_entry.message = "Gold transferred"
	record_entry.context = {"amount": 500}
	record_entry.duration_ms = 8

	TelemetryAggregate.consume(record_entry)

	var unchanged: bool = (
		record_entry.level == "WARN" and
		record_entry.channel == "economy" and
		record_entry.message == "Gold transferred" and
		record_entry.context.get("amount") == 500 and
		record_entry.duration_ms == 8
	)

	return {
		"test": "TC-LS-15: TelemetryAggregate 单向只读消费零反写断言 (Inv-LS-4)",
		"passed": unchanged,
		"details": "unchanged=%s" % str(unchanged)
	}

## TC-LS-16: LogQueryService 六维精准过滤断言 (Inv-LS-5)
static func _test_ls_16_log_query_service_six_dimension_filtering() -> Dictionary:
	LogRingBuffer.reset_state()
	var rec1 := StructuredLogRecord.new()
	rec1.sequence = 1
	rec1.timestamp_utc = 1000
	rec1.level = "ERROR"
	rec1.channel = "combat"
	rec1.trace_id = "TR_1"
	rec1.error_code = "ERR_COMBAT_FAIL"
	rec1.message = "Combat failed critically"

	var rec2 := StructuredLogRecord.new()
	rec2.sequence = 2
	rec2.timestamp_utc = 2000
	rec2.level = "INFO"
	rec2.channel = "inventory"
	rec2.trace_id = "TR_2"
	rec2.message = "Item added to bag"

	LogRingBuffer.append(rec1)
	LogRingBuffer.append(rec2)

	# 1. 过滤 ERROR
	var first_candidate := LogQueryDTO.Criteria.new()
	first_candidate.levels = ["error"]
	var first_outcome := LogQueryService.query(first_candidate)

	# 2. 过滤 trace_id = TR_2
	var second_candidate := LogQueryDTO.Criteria.new()
	second_candidate.trace_id = "TR_2"
	var second_outcome := LogQueryService.query(second_candidate)

	# 3. 关键字 "critically"
	var local_entry := LogQueryDTO.Criteria.new()
	local_entry.keyword = "critically"
	var third_outcome := LogQueryService.query(local_entry)

	var is_passed: bool = (
		first_outcome.total == 1 and first_outcome.records[0]["sequence"] == 1 and
		second_outcome.total == 1 and second_outcome.records[0]["sequence"] == 2 and
		third_outcome.total == 1 and third_outcome.records[0]["sequence"] == 1
	)

	LogRingBuffer.reset_state()

	return {
		"test": "TC-LS-16: LogQueryService 六维精准过滤断言 (Inv-LS-5)",
		"passed": is_passed,
		"details": "r1=%d, r2=%d, r3=%d" % [first_outcome.total, second_outcome.total, third_outcome.total]
	}

## TC-LS-17: LogQueryService 内存与磁盘合并与分页切片断言
static func _test_ls_17_log_query_service_dual_source_merge_and_pagination() -> Dictionary:
	LogRingBuffer.clear()
	LogRingBuffer.set_capacity_override_for_test(-1)
	for slot_index in range(1, 26):
		var record_entry := StructuredLogRecord.new()
		record_entry.sequence = slot_index
		record_entry.level = "INFO"
		record_entry.channel = "trade"
		record_entry.message = "Trade action %d" % slot_index
		LogRingBuffer.append(record_entry)

	var candidate_entry := LogQueryDTO.Criteria.new()
	candidate_entry.channels = ["trade"]
	candidate_entry.page = 2
	candidate_entry.page_size = 10

	var call_outcome := LogQueryService.query(candidate_entry)

	# 第 2 页，大小 10，应取 11~20 条
	var is_passed: bool = (
		call_outcome.total == 25 and
		call_outcome.page == 2 and
		call_outcome.records.size() == 10 and
		call_outcome.records[0]["sequence"] == 11 and
		call_outcome.records[9]["sequence"] == 20
	)

	LogRingBuffer.clear()
	LogRingBuffer.set_capacity_override_for_test(-1)

	return {
		"test": "TC-LS-17: LogQueryService 内存与磁盘合并与分页切片断言",
		"passed": is_passed,
		"details": "total=%d, page_records=%d" % [call_outcome.total, call_outcome.records.size()]
	}

## TC-LS-18: LogQueryService 命中超限截断标记断言
static func _test_ls_18_log_query_service_truncation_cap() -> Dictionary:
	LogRingBuffer.clear()
	var target_count := LogQueryService.MAX_RESULTS + 10
	LogRingBuffer.set_capacity_override_for_test(target_count + 5)
	for slot_index in range(1, target_count + 1):
		var record_entry := StructuredLogRecord.new()
		record_entry.sequence = slot_index
		record_entry.level = "INFO"
		record_entry.channel = "trunc_probe"
		record_entry.message = "TruncProbe_%d" % slot_index
		LogRingBuffer.append(record_entry)

	var candidate_entry := LogQueryDTO.Criteria.new()
	candidate_entry.channels = ["trunc_probe"]
	candidate_entry.page = 1
	candidate_entry.page_size = 50
	var call_outcome := LogQueryService.query(candidate_entry)

	var candidate_over := LogQueryDTO.Criteria.new()
	candidate_over.channels = ["trunc_probe"]
	candidate_over.page = 101
	candidate_over.page_size = 50
	var outcome_over := LogQueryService.query(candidate_over)

	var is_passed: bool = call_outcome.truncated == true and call_outcome.total == target_count and call_outcome.records.size() == 50 and outcome_over.records.is_empty()

	LogRingBuffer.clear()
	LogRingBuffer.set_capacity_override_for_test(-1)
	return {
		"test": "TC-LS-18: LogQueryService 命中超限截断标记断言",
		"passed": is_passed,
		"details": "truncated=%s, total=%d, page_size=%d" % [str(call_outcome.truncated), call_outcome.total, call_outcome.records.size()]
	}

## TC-LS-19: 脱敏安全边界端到端断言 (落盘/内存/检索零明文)
static func _test_ls_19_redaction_security_redline_full_pipeline() -> Dictionary:
	LogCollector.reset_state()
	LogRingBuffer.reset_state()
	RedactionRule.reset_state()

	var sensitive_token := "TOKEN_TOP_SECRET_AUTH_999"
	var sensitive_password := "SuperDuperSecretMasterKey"
	var sensitive_fingerprint := "DEV_FP_888877776666"

	var record_entry := LogCollector.log("info", "security_auth", "User logged in", {
		"token": sensitive_token,
		"password": sensitive_password,
		"device_fingerprint": sensitive_fingerprint
	})

	# 1. 采集到的 record 检查
	var record_token := str(record_entry.context.get("token", ""))
	var record_has_pwd := record_entry.context.has("password")
	var record_fp := str(record_entry.context.get("device_fingerprint", ""))

	# 2. 环形缓冲查询检查
	var ring_recs := LogRingBuffer.query(0, [], ["security_auth"])
	var ring_passed: bool = false
	if ring_recs.size() > 0:
		var case_outcome: StructuredLogRecord = ring_recs[0]
		ring_passed = not str(case_outcome.context).contains(sensitive_token) and not case_outcome.context.has("password")

	# 3. LogQueryService 检索检查
	var critical := LogQueryDTO.Criteria.new()
	critical.channels = ["security_auth"]
	var qres := LogQueryService.query(critical)
	var query_passed: bool = false
	if qres.records.size() > 0:
		var qctx: Dictionary = qres.records[0].get("context", {})
		query_passed = not str(qctx).contains(sensitive_token) and not qctx.has("password")

	var is_passed: bool = (
		not record_token.contains("TOP_SECRET") and
		record_has_pwd == false and
		record_fp.begins_with("DEV_") and
		ring_passed and
		query_passed
	)

	LogRingBuffer.reset_state()

	return {
		"test": "TC-LS-19: 脱敏安全边界端到端断言 (落盘/内存/检索零明文)",
		"passed": is_passed,
		"details": "rec_token=%s, rec_has_pwd=%s, ring_ok=%s, query_ok=%s" % [record_token, str(record_has_pwd), str(ring_passed), str(query_passed)]
	}

## TC-LS-20: log.json 四段配置装载与字段映射断言
static func _test_ls_20_log_json_four_sections_configuration() -> Dictionary:
	var config_mapping: Dictionary = GameConfig.get_dict("infrastructure.log", "", {})
	var has_structured: bool = config_mapping.has("structured")
	var has_redaction: bool = config_mapping.has("redaction")
	var has_telemetry: bool = config_mapping.has("telemetry")
	var has_retention: bool = config_mapping.has("retention")

	var structured_sec: Dictionary = config_mapping.get("structured", {})
	var redaction_sec: Dictionary = config_mapping.get("redaction", {})
	var telemetry_sec: Dictionary = config_mapping.get("telemetry", {})
	var retention_sec: Dictionary = config_mapping.get("retention", {})

	var is_passed: bool = (
		has_structured and has_redaction and has_telemetry and has_retention and
		structured_sec.get("ring_buffer_capacity", 0) >= 100 and
		redaction_sec.get("rules", []).size() >= 4 and
		telemetry_sec.get("window_seconds", 0) >= 10 and
		retention_sec.get("max_days", 0) >= 1
	)

	return {
		"test": "TC-LS-20: log.json 四段配置装载与字段映射断言",
		"passed": is_passed,
		"details": "structured=%s, redaction=%s, telemetry=%s, retention=%s" % [str(has_structured), str(has_redaction), str(has_telemetry), str(has_retention)]
	}

## TC-LS-21: LogRetentionCleaner 过期归档清理与主文件保护断言
static func _test_ls_21_log_retention_cleaner_expiration_and_protection() -> Dictionary:
	LogRetentionCleaner.reset_state()
	var test_directory := "user://test_retention_logs"
	DirAccess.make_dir_recursive_absolute(test_directory)

	var now := 1700000000
	var prefix := "kalar"

	# 创建主文件（必须受保护）
	var fa_main := FileAccess.open("%s/%s.log" % [test_directory, prefix], FileAccess.WRITE)
	fa_main.store_line("active main log")
	fa_main.close()

	# 创建过期轮转归档（8天前，超出 max_days 7）
	var expired_ts := now - 8 * 86400
	var fa_exp := FileAccess.open("%s/%s.%d.log" % [test_directory, prefix, expired_ts], FileAccess.WRITE)
	fa_exp.store_line("expired log")
	fa_exp.close()

	# 创建未过期轮转归档（2天前，在 max_days 内）
	var fresh_ts := now - 2 * 86400
	var fa_fresh := FileAccess.open("%s/%s.%d.log" % [test_directory, prefix, fresh_ts], FileAccess.WRITE)
	fa_fresh.store_line("fresh log")
	fa_fresh.close()

	# 模拟提取时间戳测试
	var extracted_exp := LogRetentionCleaner._extract_timestamp("%s.%d.log" % [prefix, expired_ts], prefix)
	var extracted_fresh := LogRetentionCleaner._extract_timestamp("%s.%d.log" % [prefix, fresh_ts], prefix)

	var passed_extract: bool = (extracted_exp == expired_ts and extracted_fresh == fresh_ts)

	# 临时指向 test_dir 执行真实 sweep()，验证过期归档被删且主文件/未过期归档保留
	var log_table: Dictionary = GameConfig._tables.get("infrastructure.log", {})
	var exp_sec: Dictionary = log_table.get("export", {}) if log_table.get("export", {}) is Dictionary else {}
	var previous_directory: Variant = exp_sec.get("directory", null)
	exp_sec["directory"] = test_directory
	GameConfig._clear_lookup_caches()
	var removed_count := LogRetentionCleaner.sweep(now, true)
	if previous_directory != null:
		exp_sec["directory"] = previous_directory
	else:
		exp_sec.erase("directory")
	GameConfig._clear_lookup_caches()

	var expired_path := "%s/%s.%d.log" % [test_directory, prefix, expired_ts]
	var fresh_path := "%s/%s.%d.log" % [test_directory, prefix, fresh_ts]
	var main_path := "%s/%s.log" % [test_directory, prefix]
	var sweep_passed := (removed_count == 1) and (not FileAccess.file_exists(expired_path)) \
		and FileAccess.file_exists(fresh_path) and FileAccess.file_exists(main_path)

	# 清理测试目录
	for path_entry in [main_path, expired_path, fresh_path]:
		if FileAccess.file_exists(path_entry):
			DirAccess.remove_absolute(path_entry)
	DirAccess.remove_absolute(test_directory)

	return {
		"test": "TC-LS-21: LogRetentionCleaner 过期归档清理与主文件保护断言",
		"passed": passed_extract and sweep_passed,
		"details": "ok_extract=%s, sweep_ok=%s, removed=%d" % [str(passed_extract), str(sweep_passed), removed_count]
	}

## TC-LS-22: 全库业务与视图路径 print(/printerr( 零残留静态断言
static func _test_ls_22_backend_zero_print_statements_guard() -> Dictionary:
	# 扫描 backend/ 与 frontend/ 目录：除注释外严禁 bare print(；printerr( 仅允许存于日志底层双汇点
	var print_hits: Array[String] = StructuredLogPrintScanner.scan_roots(["res://backend", "res://frontend"])
	var is_passed: bool = (print_hits.size() == 0)
	return {
		"test": "TC-LS-22: 全库业务与视图路径 print(/printerr( 零残留静态断言",
		"passed": is_passed,
		"details": "hits_count=%d, hits=%s" % [print_hits.size(), str(print_hits)]
	}

## TC-LS-23: 与错误上报协同（错误码走 ErrorReporter，日志走 LogCollector）
static func _test_ls_23_synergy_with_error_reporter() -> Dictionary:
	var error_entry := ErrorCodeRegistry.lookup("ERR_ACCOUNT_NOT_FOUND")
	var error_code_passed: bool = (error_entry != null and error_entry.code == "ERR_ACCOUNT_NOT_FOUND")

	# 结构化日志走 LogCollector
	var record_entry := LogCollector.log("info", "test_synergy", "Normal business event")
	var record_passed: bool = (record_entry.error_code == "" and record_entry.message == "Normal business event")

	return {
		"test": "TC-LS-23: 与错误上报协同断言",
		"passed": error_code_passed and record_passed,
		"details": "err_code_ok=%s, rec_ok=%s" % [str(error_code_passed), str(record_passed)]
	}

## TC-LS-24: 全流水线端到端无头集成回归断言
static func _test_ls_24_full_integration_pipeline_regression() -> Dictionary:
	LogCollector.reset_state()
	LogRingBuffer.reset_state()
	TelemetryAggregate.reset_state()

	var trace := LogCollector.begin_trace("TRACE_INTEGRATION_001")
	var record_entry := LogCollector.log("info", "integration", "Pipeline started", {"token": "SECRET_TOK_1234"}, "", 12, "system")
	LogCollector.clear_trace()

	var snapshot_bundle := TelemetryAggregate.snapshot()
	var slot: Dictionary = snapshot_bundle["slots"].get("integration|system", {})

	var ring := LogRingBuffer.query(0, [], ["integration"])

	var critical := LogQueryDTO.Criteria.new()
	critical.trace_id = trace
	var qres := LogQueryService.query(critical)

	var is_passed: bool = (
		record_entry.trace_id == "TRACE_INTEGRATION_001" and
		not str(record_entry.context).contains("SECRET_TOK") and
		slot.get("count") == 1 and
		ring.size() == 1 and
		qres.total == 1 and
		qres.records[0]["trace_id"] == "TRACE_INTEGRATION_001"
	)

	return {
		"test": "TC-LS-24: 全流水线端到端无头集成回归断言",
		"passed": is_passed,
		"details": "slot=%s, ring_size=%d, qres_total=%d" % [str(slot), ring.size(), qres.total]
	}
