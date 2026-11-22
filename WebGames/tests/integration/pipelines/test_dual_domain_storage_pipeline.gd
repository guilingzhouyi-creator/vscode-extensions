# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_dual_domain_storage_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 覆盖主要数据快速恢复、最小世界状态 DTO 往返、辅助资源工作池并发调度、 取消令牌控制、主线程切片预算流控、空间预加载滑动窗口、DAG 定向热重载
# 与九维观测度量看板端到端无头断言。 需求源: 路线图规划阶段双域储存架构与流式加载规范
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：双域储存架构与异步流式加载端到端流水线
# ==============================================================================

## TestDualDomainStoragePipeline：覆盖主要数据快速恢复、最小世界状态 DTO 往返、辅助资源工作池并发调度、 取消令牌控制、主线程切片预算流控、空间预加载
class_name TestDualDomainStoragePipeline
extends TestCase

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array[Dictionary] = []
	results.append(test_primary_storage_fast_recovery())
	results.append(test_auxiliary_worker_pool_priority_and_cancellation())
	results.append(test_frame_budget_dispatcher_time_slicing())
	results.append(test_preload_window_governor_spatial_filtering())
	results.append(test_resource_dependency_dag_and_targeted_hot_reload())
	results.append(test_storage_observability_nine_metrics_snapshot())
	results.append(test_dto_serialization_and_object_pool_reset())

	return TestCase.pack_results("双域储存架构与异步流式加载流水线", results)

static func _cleanup_test_save(slot_id: String) -> void:
	var base_path := "user://saves/" + slot_id + ".kalar_save"
	DirAccess.remove_absolute(base_path)
	DirAccess.remove_absolute(base_path + ".bak")
	DirAccess.remove_absolute(base_path + ".tmp")

# ---- TC-DDS-01: 主要数据快速恢复引擎与最小世界状态提取 ----
static func test_primary_storage_fast_recovery() -> Dictionary:
	var test_slot := "test_slot_dual_01"
	_cleanup_test_save(test_slot)
	var is_passed := true

	var payload := {
		"account": {"account_id": "ACC_DUAL_99"},
		"character": {"name": "KalarGuardian", "level": 12},
		"lifecycle": {"hp": 85.0, "max_hp": 120.0},
		"world_mode": "SINGLE_PLAYER",
		"currency_economy": {"gold": 2500, "crystals": 80},
		"prologue_completed": true
	}
	var engine = PrimaryStorageEngine.get_instance()
	var save_outcome: Dictionary = engine.save_primary_data(test_slot, payload)
	is_passed = assert_true(bool(save_outcome.get("success", false)), "TC-DDS-01A: 主要世界数据原子保存应成功") and is_passed

	var restore_outcome: Dictionary = engine.quick_restore_minimal_state(test_slot)
	is_passed = assert_true(bool(restore_outcome.get("success", false)), "TC-DDS-01B: 最小世界状态快速恢复应成功") and is_passed

	var state: MinimumWorldStateDTO = restore_outcome.get("state", null)
	is_passed = assert_not_null(state, "TC-DDS-01C: 恢复的最小世界状态 DTO 不应为空") and is_passed
	if state != null:
		is_passed = assert_eq(state.account_id, "ACC_DUAL_99", "TC-DDS-01D: 账号 ID 应无损还原") and is_passed
		is_passed = assert_eq(state.character_name, "KalarGuardian", "TC-DDS-01E: 角色名应无损还原") and is_passed
		is_passed = assert_eq(state.level, 12, "TC-DDS-01F: 角色等级应一致") and is_passed
		is_passed = assert_eq(int(state.current_hp), 85, "TC-DDS-01G: 当前生命值应一致") and is_passed
		is_passed = assert_true(state.prologue_completed, "TC-DDS-01H: 序章完成标记应为 true") and is_passed
	is_passed = assert_true(float(restore_outcome.get("duration_ms", 999.0)) < 50.0, "TC-DDS-01I: 快速恢复耗时应受预算约束") and is_passed

	var is_valid: bool = engine.verify_integrity(test_slot)
	is_passed = assert_true(is_valid, "TC-DDS-01J: 完整性签名校验应通过") and is_passed

	_cleanup_test_save(test_slot)
	PrimaryStorageEngine.reset_for_tests()
	return make_result("TC-DDS-01: 主要数据快速恢复引擎与最小世界状态提取", is_passed)

# ---- TC-DDS-02: 辅助资源工作池并发调度、优先级与取消令牌 ----
static func test_auxiliary_worker_pool_priority_and_cancellation() -> Dictionary:
	AuxiliaryWorkerPool.reset_for_tests()
	var pool = AuxiliaryWorkerPool.get_instance()
	pool.set_deterministic_mode(true)
	var passed_box: Array[bool] = [true]

	var token := CancellationToken.new()
	passed_box[0] = assert_false(token.is_cancelled(), "TC-DDS-02A: 新创建取消令牌应未取消") and passed_box[0]

	# 1. 取消令牌生效断言
	token.cancel()
	passed_box[0] = assert_true(token.is_cancelled(), "TC-DDS-02B: 取消后令牌状态应为 true") and passed_box[0]

	var callback_state := {"cancelled": false, "success": false}
	var task_id: int = pool.request_resource_async("config/infrastructure/storage.json", StorageContractInterfaces.LoadPriority.NORMAL, token, func(passed_callback: bool, _payload_map: Variant, error_code_value: String):
		callback_state["cancelled"] = true
		passed_box[0] = assert_false(passed_callback, "TC-DDS-02C: 被取消的任务回调应指示失败") and passed_box[0]
		passed_box[0] = assert_eq(error_code_value, StorageContractInterfaces.ERR_TASK_CANCELLED, "TC-DDS-02D: 错误码应为 ERR_TASK_CANCELLED") and passed_box[0]
	)
	passed_box[0] = assert_true(task_id > 0, "TC-DDS-02E: 应返回有效任务 ID") and passed_box[0]
	passed_box[0] = assert_true(bool(callback_state["cancelled"]), "TC-DDS-02F: 确定性模式下取消回调应已触发") and passed_box[0]

	# 2. 正常资源异步读取与缓存断言
	var fresh_token := CancellationToken.new()
	pool.request_resource_async("config/infrastructure/storage.json", StorageContractInterfaces.LoadPriority.CRITICAL, fresh_token, func(next_passed_callback: bool, payload_map: Variant, _error_code_value: String):
		callback_state["success"] = true
		passed_box[0] = assert_true(next_passed_callback, "TC-DDS-02G: 存在资源读取应成功") and passed_box[0]
		passed_box[0] = assert_not_null(payload_map, "TC-DDS-02H: 解析数据不应为空") and passed_box[0]
	)
	passed_box[0] = assert_true(bool(callback_state["success"]), "TC-DDS-02I: 资源加载回调应成功执行") and passed_box[0]

	var cached_item: Variant = pool.get_cached_resource("config/infrastructure/storage.json")
	passed_box[0] = assert_not_null(cached_item, "TC-DDS-02J: 结果应安全写入缓存") and passed_box[0]

	var evicted: int = pool.evict_idle_resources()
	passed_box[0] = assert_gt(evicted, 0, "TC-DDS-02K: 逐出闲置资源应清空缓存") and passed_box[0]

	AuxiliaryWorkerPool.reset_for_tests()
	return make_result("TC-DDS-02: 辅助资源工作池并发调度、优先级与取消令牌", passed_box[0])

# ---- TC-DDS-03: 主线程切片预算调度器时间控制与排队 ----
static func test_frame_budget_dispatcher_time_slicing() -> Dictionary:
	FrameBudgetDispatcher.reset_for_tests()
	var dispatcher = FrameBudgetDispatcher.get_instance()
	var is_passed := true

	var counter := [0]
	var action := func() -> void:
		counter[0] += 1

	for slot_index in range(5):
		dispatcher.enqueue_submission(action, 1)

	is_passed = assert_eq(dispatcher.get_pending_count(), 5, "TC-DDS-03A: 待提交任务队列应包含 5 项") and is_passed

	var slice_outcome: Dictionary = dispatcher.pump_slice(50.0)
	is_passed = assert_eq(int(slice_outcome.get("executed_count", 0)), 5, "TC-DDS-03B: 充足预算下应全量提交") and is_passed
	is_passed = assert_eq(counter[0], 5, "TC-DDS-03C: 任务执行次数应为 5") and is_passed
	is_passed = assert_eq(dispatcher.get_pending_count(), 0, "TC-DDS-03D: 执行后队列应排空") and is_passed

	FrameBudgetDispatcher.reset_for_tests()
	return make_result("TC-DDS-03: 主线程切片预算调度器时间控制与排队", is_passed)

# ---- TC-DDS-04: 动态预加载滑动窗口管理器与空间候选过滤 ----
static func test_preload_window_governor_spatial_filtering() -> Dictionary:
	PreloadWindowGovernor.reset_for_tests()
	var governor = PreloadWindowGovernor.get_instance()
	governor.update_focus(Vector2(0, 0), "scene_hub")
	var is_passed := true

	is_passed = assert_true(governor.is_within_window(Vector2(20, 20), "scene_hub"), "TC-DDS-04A: 半径内同场景资源应在窗口内") and is_passed
	is_passed = assert_false(governor.is_within_window(Vector2(500, 500), "scene_hub"), "TC-DDS-04B: 超出半径资源应在窗口外") and is_passed
	is_passed = assert_false(governor.is_within_window(Vector2(10, 10), "scene_dungeon"), "TC-DDS-04C: 异场景资源应在窗口外") and is_passed

	var candidates := [
		{"position": Vector2(10, 10), "scene_id": "scene_hub", "name": "npc_01"},
		{"position": Vector2(300, 300), "scene_id": "scene_hub", "name": "npc_far"},
		{"position": Vector2(5, 5), "scene_id": "scene_dungeon", "name": "npc_other_scene"}
	]
	var filtered: Array = governor.filter_candidates(candidates)
	is_passed = assert_eq(filtered.size(), 1, "TC-DDS-04D: 候选过滤后应仅保留 1 个视锥内资源") and is_passed
	if not filtered.is_empty():
		is_passed = assert_eq(String(filtered[0]["name"]), "npc_01", "TC-DDS-04E: 保留的资源应为近邻资源") and is_passed

	PreloadWindowGovernor.reset_for_tests()
	return make_result("TC-DDS-04: 动态预加载滑动窗口管理器与空间候选过滤", is_passed)

# ---- TC-DDS-05: 资源依赖 DAG 失效拓扑与定向热重载容错回滚 ----
static func test_resource_dependency_dag_and_targeted_hot_reload() -> Dictionary:
	TargetedHotReloader.reset_for_tests()
	var reloader = TargetedHotReloader.get_instance()
	var dag = reloader.get_dag()
	var is_passed := true

	dag.add_dependency("item_factory", "config/items.json")
	dag.add_dependency("inventory_ui", "item_factory")

	var invalidations: Array = dag.get_invalidation_subgraph("config/items.json")
	is_passed = assert_true(invalidations.has("item_factory"), "TC-DDS-05A: 失效子图应包含直接下游 item_factory") and is_passed
	is_passed = assert_true(invalidations.has("inventory_ui"), "TC-DDS-05B: 失效子图应包含传递下游 inventory_ui") and is_passed

	# 定向热重载成功路径
	var reloaded_nodes: Array = []
	var resolver := func(node_id: String) -> Dictionary:
		reloaded_nodes.append(node_id)
		return {"success": true, "data": "updated_" + node_id}

	var reload_outcome: Dictionary = reloader.trigger_reload("config/items.json", resolver)
	is_passed = assert_true(bool(reload_outcome.get("success", false)), "TC-DDS-05C: 定向热重载应成功") and is_passed
	is_passed = assert_eq(int(reload_outcome.get("reloaded_count", 0)), 3, "TC-DDS-05D: 刷新节点数应为 3（含源节点及 2 个下游）") and is_passed

	# 定向热重载失败回滚路径
	var fail_resolver := func(node_id: String) -> Dictionary:
		if node_id == "inventory_ui":
			return {"success": false, "data": null}
		return {"success": true, "data": "ok"}

	var fail_reload_outcome: Dictionary = reloader.trigger_reload("config/items.json", fail_resolver)
	is_passed = assert_false(bool(fail_reload_outcome.get("success", true)), "TC-DDS-05E: 存在节点失败时热重载应标记失败") and is_passed
	is_passed = assert_true(bool(fail_reload_outcome.get("rollback_performed", false)), "TC-DDS-05F: 失败应触发安全回滚") and is_passed

	TargetedHotReloader.reset_for_tests()
	return make_result("TC-DDS-05: 资源依赖 DAG 失效拓扑与定向热重载容错回滚", is_passed)

# ---- TC-DDS-06: 九维储存观测指标看板聚合与快照输出 ----
static func test_storage_observability_nine_metrics_snapshot() -> Dictionary:
	StorageObservability.reset_for_tests()
	var obs = StorageObservability.get_instance()
	var is_passed := true

	obs.record_primary_recovery(4.2, 5.8)
	obs.record_auxiliary_load(2048, 10.0, false, false)
	obs.record_auxiliary_load(0, 0.5, false, true)
	obs.record_main_thread_wait(0.0)

	var snapshot: StorageMetricsDTO = obs.get_metrics_snapshot()
	is_passed = assert_not_null(snapshot, "TC-DDS-06A: 指标快照不应为空") and is_passed
	if snapshot != null:
		is_passed = assert_eq(snapshot.primary_recovery_time_ms, 4.2, "TC-DDS-06B: 主数据恢复耗时应一致") and is_passed
		is_passed = assert_eq(snapshot.time_to_first_interactive_ms, 5.8, "TC-DDS-06C: TTFI 耗时应一致") and is_passed
		is_passed = assert_gt(snapshot.auxiliary_throughput_mb_per_sec, 0.0, "TC-DDS-06D: 吞吐率应大于 0") and is_passed
		is_passed = assert_eq(snapshot.main_thread_io_wait_ms, 0.0, "TC-DDS-06E: 主线程 IO 等待应为 0") and is_passed
		is_passed = assert_eq(snapshot.cache_hit_rate, 0.5, "TC-DDS-06F: 缓存命中率应为 50%") and is_passed
		is_passed = assert_gt(snapshot.frame_submission_budget_ms, 0.0, "TC-DDS-06G: 帧预算应大于 0") and is_passed
		is_passed = assert_gt(snapshot.peak_memory_mb, 0.0, "TC-DDS-06H: 峰值内存应大于 0") and is_passed

	StorageObservability.reset_for_tests()
	return make_result("TC-DDS-06: 九维储存观测指标看板聚合与快照输出", is_passed)

# ---- TC-DDS-07: DTO 序列化往返自洽性与对象池复位契约 ----
static func test_dto_serialization_and_object_pool_reset() -> Dictionary:
	var is_passed := true
	var state_dto := MinimumWorldStateDTO.new("ACC_DTO_01", "slot_dto_01", "HeroDto", "SINGLE_PLAYER")
	state_dto.level = 8
	state_dto.current_hp = 70.0
	state_dto.max_hp = 100.0

	var mapping_data := state_dto.to_dict()
	var restored: MinimumWorldStateDTO = MinimumWorldStateDTO.from_dict(mapping_data)

	is_passed = assert_eq(restored.account_id, "ACC_DTO_01", "TC-DDS-07A: 序列化还原账号 ID 应一致") and is_passed
	is_passed = assert_eq(restored.character_name, "HeroDto", "TC-DDS-07B: 序列化还原角色名应一致") and is_passed
	is_passed = assert_eq(restored.level, 8, "TC-DDS-07C: 序列化还原等级应一致") and is_passed

	state_dto.reset_state()
	is_passed = assert_eq(state_dto.account_id, "", "TC-DDS-07D: reset_state 后账号 ID 应为空") and is_passed
	is_passed = assert_eq(state_dto.character_name, "", "TC-DDS-07E: reset_state 后角色名应为空") and is_passed

	var metrics_dto := StorageMetricsDTO.new()
	metrics_dto.primary_recovery_time_ms = 2.5
	metrics_dto.cache_hit_rate = 0.8
	var matched_mapping := metrics_dto.to_dict()
	var matched_restored: StorageMetricsDTO = StorageMetricsDTO.from_dict(matched_mapping)

	is_passed = assert_eq(matched_restored.primary_recovery_time_ms, 2.5, "TC-DDS-07F: 度量 DTO 还原耗时应一致") and is_passed
	is_passed = assert_eq(matched_restored.cache_hit_rate, 0.8, "TC-DDS-07G: 度量 DTO 还原命中率应一致") and is_passed

	metrics_dto.reset_state()
	is_passed = assert_eq(metrics_dto.primary_recovery_time_ms, 0.0, "TC-DDS-07H: reset_state 后度量耗时应清零") and is_passed

	return make_result("TC-DDS-07: DTO 序列化往返自洽性与对象池复位契约", is_passed)
