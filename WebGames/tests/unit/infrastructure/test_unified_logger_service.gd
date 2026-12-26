# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_unified_logger_service.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 验证统一英文日志格式化、分级过滤、单机/联机隔离与性能度量扩展（TC-RM-29 ~ TC-RM-36）
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：统一英文日志基础设施与度量扩展 (Unified Logger & Profiling)
# ==============================================================================

## TestUnifiedLoggerService：验证统一英文日志格式化、分级过滤、单机/联机隔离与性能度量扩展（TC-RM-29 ~ TC-RM-36）
class_name TestUnifiedLoggerService extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_logger_catalog_load())
	results.append(test_message_placeholder_formatting())
	results.append(test_undefined_event_fallback())
	results.append(test_severity_threshold_filter())
	results.append(test_severity_threshold_pass())
	results.append(test_standalone_rpc_isolation())
	results.append(test_profiling_metric_sample())
	results.append(test_profiling_metric_bounded_capacity())
	results.append(test_unified_logger_eventbus_sequence_convergence())
	results.append(test_log_collector_caller_capture_toggle())
	results.append(test_log_file_exporter_batch_and_critical_flush())

	var all_passed: bool = true
	for case_outcome in results:
		if not bool(case_outcome.get("passed", false)):
			all_passed = false
			break
	return {
		"domain": "统一英文日志基础设施与度量扩展",
		"all_passed": all_passed,
		"results": results
	}

## TC-RM-29: 统一日志初始化与模板库加载
static func test_logger_catalog_load() -> Dictionary:
	var logger := UnifiedLoggerService.new()
	logger.set_mute_console(true)
	var config_payload: Dictionary = {
		"events": {
			"TEST_EVT_1": "Item '{item_id}' loaded.",
			"TEST_EVT_2": "State '{state}' verified."
		}
	}
	logger.load_catalog_from_dict(config_payload)
	var category_key: Dictionary = logger.get_catalog()
	
	var passed: bool = (category_key.size() == 2) and (category_key.has("TEST_EVT_1")) and (category_key.has("TEST_EVT_2"))
	return {
		"test": "TC-RM-29: 统一日志初始化与模板目录全量装载",
		"passed": passed,
		"detail": "catalog_size=%d" % category_key.size()
	}

## TC-RM-30: 英文模板参数全量替换
static func test_message_placeholder_formatting() -> Dictionary:
	var logger := UnifiedLoggerService.new()
	logger.set_mute_console(true)
	logger.load_catalog_from_dict({
		"events": {
			"LOG_RES_LIFECYCLE_TRACKED": "Resource '{resource_id}' tracked under category '{category}' by owner '{owner}'."
		}
	})
	
	var record_entry: UnifiedLoggerService.LogRecord = logger.log_event(
		"LOG_RES_LIFECYCLE_TRACKED",
		"resource_governance",
		UnifiedLoggerService.Severity.INFO,
		{"resource_id": "ctrl_ui_99", "category": "UI_CONTROL_NODE", "owner": "MainHUD"}
	)
	
	var expected: String = "Resource 'ctrl_ui_99' tracked under category 'UI_CONTROL_NODE' by owner 'MainHUD'."
	var passed: bool = (record_entry != null) and (record_entry.message == expected)
	return {
		"test": "TC-RM-30: 英文日志模板占位符参数精确替换",
		"passed": passed,
		"detail": "rendered='%s'" % (record_entry.message if record_entry != null else "null")
	}

## TC-RM-31: 未定义事件码默认回退
static func test_undefined_event_fallback() -> Dictionary:
	var logger := UnifiedLoggerService.new()
	logger.set_mute_console(true)
	var record_entry: UnifiedLoggerService.LogRecord = logger.log_event(
		"UNKNOWN_EVENT_999",
		"inventory",
		UnifiedLoggerService.Severity.WARNING
	)
	
	var passed: bool = (record_entry != null) and (record_entry.message.contains("UNKNOWN_EVENT_999")) and (record_entry.message.contains("inventory"))
	return {
		"test": "TC-RM-31: 未注册事件码优雅回退至默认英文格式",
		"passed": passed,
		"detail": "rendered='%s'" % (record_entry.message if record_entry != null else "null")
	}

## TC-RM-32: 严重级别过滤门槛测试
static func test_severity_threshold_filter() -> Dictionary:
	var logger := UnifiedLoggerService.new({}, UnifiedLoggerService.Severity.ERROR)
	logger.set_mute_console(true)
	
	var record_entry: UnifiedLoggerService.LogRecord = logger.log_event(
		"LOG_INFO_TEST",
		"system",
		UnifiedLoggerService.Severity.INFO # 低于 ERROR 门槛，应被拦截
	)
	
	var passed: bool = (record_entry == null)
	return {
		"test": "TC-RM-32: 低于过滤门槛的日志事件直接静默拦截",
		"passed": passed,
		"detail": "rec_is_null=%s" % (record_entry == null)
	}

## TC-RM-33: 严重级别放行门槛测试
static func test_severity_threshold_pass() -> Dictionary:
	var logger := UnifiedLoggerService.new({}, UnifiedLoggerService.Severity.ERROR)
	logger.set_mute_console(true)
	
	var record_entry: UnifiedLoggerService.LogRecord = logger.log_event(
		"LOG_CRIT_TEST",
		"system",
		UnifiedLoggerService.Severity.CRITICAL
	)
	
	var passed: bool = (record_entry != null) and (record_entry.severity == UnifiedLoggerService.Severity.CRITICAL)
	return {
		"test": "TC-RM-33: 达到过滤门槛的日志事件正常分发放行",
		"passed": passed,
		"detail": "rec_severity=%s" % (str(record_entry.severity) if record_entry != null else "null")
	}

## TC-RM-34: 单机模式本地日志隔离阻断
static func test_standalone_rpc_isolation() -> Dictionary:
	var logger := UnifiedLoggerService.new()
	logger.set_mute_console(true)
	logger.set_standalone_mode(true)
	
	var record_entry: UnifiedLoggerService.LogRecord = logger.log_event(
		"LOCAL_TRACE_DATA",
		"standalone",
		UnifiedLoggerService.Severity.DEBUG
	)
	
	var can_rpc: bool = logger.try_dispatch_to_network_rpc(record_entry)
	var passed: bool = (not can_rpc)
	return {
		"test": "TC-RM-34: 单机模式本地调试日志网络RPC阻断拦截",
		"passed": passed,
		"detail": "can_rpc=%s" % can_rpc
	}

## TC-RM-35: 性能遥测度量样本记录
static func test_profiling_metric_sample() -> Dictionary:
	var hook := ProfilingMetricHook.new()
	hook.set_enabled(true)
	
	hook.record_metric("heap_allocated_bytes", "MEMORY", 1048576.0, {"scope": "backend"})
	hook.record_metric("tick_latency_ms", "EXECUTION_TIME", 2.5, {"module": "combat"})
	
	var mem_samples: Array = hook.get_samples_by_category("MEMORY")
	var passed: bool = (hook.sample_count() == 2) and (mem_samples.size() == 1)
	return {
		"test": "TC-RM-35: 性能度量探针分类指标采样与存储",
		"passed": passed,
		"detail": "total_samples=%d, mem_samples=%d" % [hook.sample_count(), mem_samples.size()]
	}

## TC-RM-36: 性能遥测度量容量有界约束
static func test_profiling_metric_bounded_capacity() -> Dictionary:
	var hook := ProfilingMetricHook.new(20) # 容量 20
	hook.set_enabled(true)
	
	for slot_index in range(35):
		hook.record_metric("sample_%d" % slot_index, "TICK_LATENCY", float(slot_index))
	
	var passed: bool = (hook.sample_count() == 20)
	return {
		"test": "TC-RM-36: 性能度量队列容量有界硬约束防内存泄漏",
		"passed": passed,
		"detail": "sample_count=%d" % hook.sample_count()
	}

## TC-RM-37: 统一日志服务收敛至 EventBusCore 序号签发与入环对账
static func test_unified_logger_eventbus_sequence_convergence() -> Dictionary:
	var logger := UnifiedLoggerService.new()
	logger.set_mute_console(true)
	logger.load_catalog_from_dict({
		"events": {
			"TEST_CONVERGENCE_01": "Convergence test event in domain {domain}."
		}
	})
	var record_entry: UnifiedLoggerService.LogRecord = logger.log_event(
		"TEST_CONVERGENCE_01",
		"governance",
		UnifiedLoggerService.Severity.INFO
	)

	var passed_sequence: bool = (record_entry != null) and (record_entry.sequence > 0)
	var passed_envelope: bool = (record_entry != null) and (int(record_entry.to_dict().get("sequence", 0)) == record_entry.sequence)
	return {
		"test": "TC-RM-37: 统一日志服务收敛至 EventBusCore 序号签发与入环对账",
		"passed": passed_sequence and passed_envelope,
		"detail": "rec_sequence=%d" % (record_entry.sequence if record_entry != null else 0)
	}

## TC-RM-38: LogCollector 反射调用栈按需抓取门槛切换断言
static func test_log_collector_caller_capture_toggle() -> Dictionary:
	LogCollector.reset_state()
	LogCollector.set_caller_capture_enabled(false)
	var record_disabled := LogCollector.log("info", "test_domain", "Caller disabled test")
	var disabled_empty: bool = record_disabled.source_file.is_empty() and record_disabled.source_line == 0

	LogCollector.set_caller_capture_enabled(true)
	var record_enabled := LogCollector.log("info", "test_domain", "Caller enabled test")
	var enabled_passed: bool = record_enabled.source_file.ends_with(".gd") and record_enabled.source_line > 0

	LogCollector.reset_state()
	return {
		"test": "TC-RM-38: LogCollector 反射调用栈按需抓取门槛切换断言",
		"passed": disabled_empty and enabled_passed,
		"detail": "disabled_empty=%s, enabled_ok=%s" % [str(disabled_empty), str(enabled_passed)]
	}

## TC-RM-39: LogFileExporter 批处理缓冲与紧急刷盘屏障断言
static func test_log_file_exporter_batch_and_critical_flush() -> Dictionary:
	LogFileExporter.reset_for_test()
	var test_directory := "user://test_batch_logs_tc39"
	if DirAccess.dir_exists_absolute(test_directory):
		var entry_map := DirAccess.open(test_directory)
		if entry_map != null:
			for file_entry in entry_map.get_files():
				DirAccess.remove_absolute("%s/%s" % [test_directory, file_entry])

	var config_payload := LogExportConfigDTO.new()
	config_payload.enabled = true
	config_payload.directory = test_directory
	config_payload.file_prefix = "batch_tc39"
	config_payload.min_level = "info"
	config_payload.max_bytes = 1048576
	config_payload.max_files = 2
	LogFileExporter._config = config_payload
	LogFileExporter._config_version = GameConfig.config_reload_version()
	LogFileExporter._batch_threshold = 4

	var first_outcome := LogRecordDTO.new()
	first_outcome.level = "INFO"
	first_outcome.message = "Batch line 1"
	var second_outcome := LogRecordDTO.new()
	second_outcome.level = "INFO"
	second_outcome.message = "Batch line 2"

	LogFileExporter.consume(first_outcome)
	LogFileExporter.consume(second_outcome)
	var buffered_passed: bool = (LogFileExporter._pending_batch.size() == 2) and (LogFileExporter._exported_count == 0)

	var case_error := LogRecordDTO.new()
	case_error.level = "ERROR"
	case_error.message = "Critical triggers immediate barrier flush"
	LogFileExporter.consume(case_error)
	var flushed_passed: bool = (LogFileExporter._pending_batch.size() == 0) and (LogFileExporter._exported_count == 3)

	if DirAccess.dir_exists_absolute(test_directory):
		var next_entry_map := DirAccess.open(test_directory)
		if next_entry_map != null:
			for next_file_entry in next_entry_map.get_files():
				DirAccess.remove_absolute("%s/%s" % [test_directory, next_file_entry])
		DirAccess.remove_absolute(test_directory)
	LogFileExporter.reset_for_test()

	return {
		"test": "TC-RM-39: LogFileExporter 批处理缓冲与紧急刷盘屏障断言",
		"passed": buffered_passed and flushed_passed,
		"detail": "buffered_ok=%s, flushed_ok=%s" % [str(buffered_passed), str(flushed_passed)]
	}
