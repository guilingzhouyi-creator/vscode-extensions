# ==============================================================================
# 模块归属: 测试体系 (Tests · Backend Domain Unit Tests)
# 文件路径: res://tests/unit/domains/test_telemetry_account_lifecycle.gd
# 架构定位: Backend Domain Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/domains/ | 下游: tests/reports/
# 职责说明: 卡拉尔世界引擎 (Kalar World Engine) - Vol 42 旁路遥测与账户生命周期单元测试
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: test_telemetry_account_lifecycle 测试契约
# ==============================================================================

## TestTelemetryAccountLifecycleDomain：卡拉尔世界引擎 (Kalar World Engine) - Vol 42 旁路遥测与账户生命周期单元测试
class_name TestTelemetryAccountLifecycleDomain
extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	var domain_name: String = "Domain 42: 旁路遥测数据总线与账户留存统计系统"

	results.append(_test_ring_buffer_ingestion_and_overflow())
	results.append(_test_batch_flush_operations())
	results.append(_test_account_lifecycle_funnel_transitions())

	var passed_count := 0
	for case_outcome in results:
		if case_outcome.get("passed", false):
			passed_count += 1

	return {
		"domain": domain_name,
		"passed_count": passed_count,
		"total_count": results.size(),
		"all_passed": (passed_count == results.size()),
		"results": results
	}

static func _test_ring_buffer_ingestion_and_overflow() -> Dictionary:
	var engine := TelemetrySidecarEngine.new()
	engine.max_buffer_capacity = 5 # 设置较小缓冲区以便测试溢出

	# 写入 7 条事件
	for slot_index in range(7):
		engine.record_event("HEARTBEAT", "ACC_001", { "seq": slot_index }, 1000 + slot_index)

	# 缓冲区应保持在容量上限 5，最旧的前 2 条被剔除
	var count_passed: Variant = (engine.get_buffer_count() == 5)
	var batch = engine.flush_events_batch()
	var first_sequence = batch[0].payload_attributes.get("seq", -1) # 应当是 2

	var passed: Variant = count_passed and (first_sequence == 2) and (batch.size() == 5)
	return {
		"test": "TC-TELEMETRY-01: 旁路环形缓冲区异步写入与溢出淘汰保护",
		"passed": passed
	}

static func _test_batch_flush_operations() -> Dictionary:
	var engine := TelemetrySidecarEngine.new()
	engine.record_event("CLICK_BUTTON", "ACC_002", {}, 1000)
	engine.record_event("OPEN_BAG", "ACC_002", {}, 1001)

	var batch = engine.flush_events_batch()
	var count_after = engine.get_buffer_count()

	var passed: Variant = (batch.size() == 2) and (count_after == 0)
	return {
		"test": "TC-TELEMETRY-02: 遥测数据批次提取与缓冲区安全重置",
		"passed": passed
	}

static func _test_account_lifecycle_funnel_transitions() -> Dictionary:
	var engine := TelemetrySidecarEngine.new()

	var first_entry = AccountLifecyclePipeline.track_stage_transition(engine, "ACC_HERO", AccountLifecyclePipeline.LifecycleStage.REGISTER_SUCCESS, 1000)
	var second_entry = AccountLifecyclePipeline.track_stage_transition(engine, "ACC_HERO", AccountLifecyclePipeline.LifecycleStage.ENTER_WORLD, 1005)
	var local_entry = AccountLifecyclePipeline.track_stage_transition(engine, "ACC_HERO", AccountLifecyclePipeline.LifecycleStage.LOGOUT_NORMAL, 1060, 55.0)

	var passed: Variant = (first_entry.event_name == "ACCOUNT_REGISTER_SUCCESS") and \
				 (second_entry.event_name == "ENTER_WORLD") and \
				 (local_entry.event_name == "LOGOUT_NORMAL") and \
				 (local_entry.session_duration_seconds == 55.0)

	return {
		"test": "TC-TELEMETRY-03: 账户全生命周期阶段漏斗状态流转追踪",
		"passed": passed
	}
