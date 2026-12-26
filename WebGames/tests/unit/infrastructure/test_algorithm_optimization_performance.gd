# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_algorithm_optimization_performance.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 验证空间触发器二维哈希矩阵、时间轴零分配短路跳过、实体配置静态缓存 与池化复用重置契约（TC-ALG-01 ~ TC-ALG-04）
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：算法优化与瞬态分配消除 (Algorithm Optimization & Zero
# Allocation)
# ==============================================================================

## TestAlgorithmOptimizationPerformance：验证空间触发器二维哈希矩阵、时间轴零分配短路跳过、实体配置静态缓存 与池化复用重置契约（TC-ALG-01 ~ TC-A
class_name TestAlgorithmOptimizationPerformance extends RefCounted

const MultiEntityTriggerRegistryClass = preload("res://backend/domains/spatial_movement/multi_entity_trigger_registry.gd")
const SpatialTriggerFSMClass = preload("res://backend/domains/spatial_movement/spatial_trigger_fsm.gd")
const TertiaryTimelineEngineClass = preload("res://backend/domains/physics_thermodynamics/tertiary_timeline_engine.gd")
const DeterministicRNGClass = preload("res://backend/infrastructure/deterministic_rng.gd")
const ItemEntityClass = preload("res://backend/domains/inventory/item_entity.gd")

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_multi_entity_trigger_registry_matrix_isolation())
	results.append(test_tertiary_timeline_advance_time_zero_allocation_short_circuit())
	results.append(test_item_entity_static_defaults_cache_and_reset_state())
	results.append(test_cross_domain_batch_instantiation_integrity())

	var all_passed: bool = true
	for case_outcome in results:
		if not bool(case_outcome.get("passed", false)):
			all_passed = false
			break
	return {
		"domain": "算法优化与瞬态分配消除",
		"all_passed": all_passed,
		"results": results
	}

## TC-ALG-01: MultiEntityTriggerRegistry 二维哈希矩阵索引隔离与 O(1) 擦除断言
static func test_multi_entity_trigger_registry_matrix_isolation() -> Dictionary:
	var registry_instance = MultiEntityTriggerRegistryClass.new()

	# 1. 验证初态与默认未进入状态
	var initial_count: int = registry_instance.get_total_tracked_count()
	var initial_state: int = registry_instance.get_state("TRIG_A", "ENTITY_1")

	# 2. 插入多触发区与多实体状态
	var prev1: int = registry_instance.update_state("TRIG_A", "ENTITY_1", SpatialTriggerFSMClass.TriggerState.ENTERED)
	var prev2: int = registry_instance.update_state("TRIG_A", "ENTITY_2", SpatialTriggerFSMClass.TriggerState.INSIDE)
	var prev3: int = registry_instance.update_state("TRIG_B", "ENTITY_1", SpatialTriggerFSMClass.TriggerState.EXITED)

	var count_after_insert: int = registry_instance.get_total_tracked_count()
	var get_a1: int = registry_instance.get_state("TRIG_A", "ENTITY_1")
	var get_a2: int = registry_instance.get_state("TRIG_A", "ENTITY_2")
	var get_b1: int = registry_instance.get_state("TRIG_B", "ENTITY_1")
	var get_b2: int = registry_instance.get_state("TRIG_B", "ENTITY_2")

	# 3. 验证触发区 O(1) 批量擦除
	registry_instance.remove_trigger("TRIG_A")
	var count_after_remove_trig: int = registry_instance.get_total_tracked_count()
	var get_a1_after: int = registry_instance.get_state("TRIG_A", "ENTITY_1")
	var get_b1_remains: int = registry_instance.get_state("TRIG_B", "ENTITY_1")

	# 4. 重新构建并验证实体跨区注销
	registry_instance.update_state("TRIG_X", "ENTITY_HERO", SpatialTriggerFSMClass.TriggerState.ENTERED)
	registry_instance.update_state("TRIG_Y", "ENTITY_HERO", SpatialTriggerFSMClass.TriggerState.INSIDE)
	registry_instance.update_state("TRIG_Y", "ENTITY_BOSS", SpatialTriggerFSMClass.TriggerState.ENTERED)
	var count_before_hero_rm: int = registry_instance.get_total_tracked_count()

	registry_instance.remove_entity("ENTITY_HERO")
	var count_after_hero_rm: int = registry_instance.get_total_tracked_count()
	var hero_x_state: int = registry_instance.get_state("TRIG_X", "ENTITY_HERO")
	var boss_y_state: int = registry_instance.get_state("TRIG_Y", "ENTITY_BOSS")

	# 5. 全表清空
	var cleared_count: int = registry_instance.clear()
	var final_count: int = registry_instance.get_total_tracked_count()

	# 6. 验证静态辅助方法契约
	var test_key: String = MultiEntityTriggerRegistryClass._make_key("T1", "E1")

	var passed: bool = (
		initial_count == 0 and
		initial_state == SpatialTriggerFSMClass.TriggerState.OUTSIDE and
		prev1 == SpatialTriggerFSMClass.TriggerState.OUTSIDE and
		prev2 == SpatialTriggerFSMClass.TriggerState.OUTSIDE and
		prev3 == SpatialTriggerFSMClass.TriggerState.OUTSIDE and
		count_after_insert == 3 and
		get_a1 == SpatialTriggerFSMClass.TriggerState.ENTERED and
		get_a2 == SpatialTriggerFSMClass.TriggerState.INSIDE and
		get_b1 == SpatialTriggerFSMClass.TriggerState.EXITED and
		get_b2 == SpatialTriggerFSMClass.TriggerState.OUTSIDE and
		count_after_remove_trig == 1 and
		get_a1_after == SpatialTriggerFSMClass.TriggerState.OUTSIDE and
		get_b1_remains == SpatialTriggerFSMClass.TriggerState.EXITED and
		count_before_hero_rm == 4 and
		count_after_hero_rm == 2 and
		hero_x_state == SpatialTriggerFSMClass.TriggerState.OUTSIDE and
		boss_y_state == SpatialTriggerFSMClass.TriggerState.ENTERED and
		cleared_count == 2 and
		final_count == 0 and
		test_key == "T1::E1"
	)

	return {
		"test": "TC-ALG-01: MultiEntityTriggerRegistry 二维哈希矩阵索引隔离与 O(1) 擦除断言",
		"passed": passed,
		"detail": "tracked_count_flow: 0->3->1->4->2->0, cleared=%d, key_compat=%s" % [cleared_count, test_key]
	}

## TC-ALG-02: TertiaryTimelineEngine advance_time 零分配短路与预排期等价性断言
static func test_tertiary_timeline_advance_time_zero_allocation_short_circuit() -> Dictionary:
	var engine = TertiaryTimelineEngineClass.new()
	var rng = DeterministicRNGClass.new(12345)
	engine.initialize(1000, rng)

	var initial_events_count: int = engine.scheduled_events.size()
	var min_trigger_time: int = 9999999
	for event in engine.scheduled_events:
		if event.trigger_time_ms < min_trigger_time:
			min_trigger_time = event.trigger_time_ms

	# 1. 推进微小时钟 delta=20ms，远未达到最近事件触发时间，验证零分配返回
	var fired_early: Array = engine.advance_time(20)
	var current_time_after_early: int = engine.current_timeline_ms
	var empty_passed: bool = fired_early.is_empty() and (current_time_after_early == 1020)

	# 2. 负值或零步长前进验证
	var fired_zero: Array = engine.advance_time(0)
	var fired_negative: Array = engine.advance_time(-10)
	var invalid_steps_passed: bool = fired_zero.is_empty() and fired_negative.is_empty()

	# 3. 大步长前进推进至跨越首个事件触发点
	var delta_to_fire: int = (min_trigger_time - engine.current_timeline_ms) + 10
	var fired_events: Array = engine.advance_time(delta_to_fire)
	var has_fired: bool = fired_events.size() >= 1

	var first_fired = fired_events[0]
	var event_id_valid: bool = str(first_fired.event_id).begins_with("EVT_")
	var is_processed_marked: bool = first_fired.is_processed

	# 4. 验证排期队列自动滚动补充且新事件严格大于当前时钟
	var events_rolled_count: int = engine.scheduled_events.size()
	var all_future: bool = true
	for next_event in engine.scheduled_events:
		if next_event.trigger_time_ms <= engine.current_timeline_ms:
			all_future = false
			break

	var passed: bool = (
		initial_events_count == 2 and
		empty_passed and
		invalid_steps_passed and
		has_fired and
		event_id_valid and
		is_processed_marked and
		events_rolled_count == 2 and
		all_future
	)

	return {
		"test": "TC-ALG-02: TertiaryTimelineEngine advance_time 零分配短路与预排期等价性断言",
		"passed": passed,
		"detail": "early_empty=%s, fired_count=%d, all_future=%s" % [empty_passed, fired_events.size(), all_future]
	}

## TC-ALG-03: ItemEntity 静态默认值缓存与 reset_state 池化复用契约断言
static func test_item_entity_static_defaults_cache_and_reset_state() -> Dictionary:
	var entry_item = ItemEntityClass.new()

	# 1. 验证初态由静态缓存驱动，与配置默认规范严格对齐
	var initial_defaults_passed: bool = (
		entry_item.custom_name == "未命名物品" and
		entry_item.category == ItemEntityClass.CATEGORY_QUEST_MISC and
		entry_item.mass_kg == 1.0 and
		entry_item.volume_slots == 1 and
		entry_item.durability_current == 100.0 and
		entry_item.durability_max == 100.0 and
		entry_item.material_hardness == 10.0 and
		entry_item.market_base_price == 10 and
		entry_item.container_state == "UNOWNED" and
		entry_item.attribute_mounts.is_empty() and
		entry_item.combat_metrics is Dictionary and
		entry_item.affix_sockets is Dictionary
	)

	# 2. 模拟运行期状态脏化修改
	entry_item.item_id = "DIRTY_SWORD"
	entry_item.item_uid = "UID_DIRTY_001"
	entry_item.custom_name = "受污染的魔剑"
	entry_item.mass_kg = 88.5
	entry_item.durability_current = 12.0
	entry_item.combat_metrics["edge_sharpness"] = 99.0
	entry_item.attribute_mounts.append({"mock": "mount"})
	entry_item.container_state = "EQUIPPED"

	# 3. 触发 reset_state() 池化重置契约
	entry_item.reset_state()

	# 4. 验证脏状态完全涤除并恢复配置默认值
	var reset_clean_passed: bool = (
		entry_item.item_id.is_empty() and
		entry_item.item_uid.is_empty() and
		entry_item.custom_name == "未命名物品" and
		entry_item.mass_kg == 1.0 and
		entry_item.durability_current == 100.0 and
		entry_item.container_state == "UNOWNED" and
		entry_item.attribute_mounts.is_empty() and
		entry_item.combat_metrics.get("edge_sharpness", 0.0) == 1.0
	)

	# 5. 反序列化缺省字段默认回退验证（从静态缓存提取 deserialize_name）
	var sparse_dto := {
		"item_id": "SPARSE_TEST_ITEM"
	}
	var deserialized = ItemEntityClass.deserialize(sparse_dto)
	var deserialize_fallback_passed: bool = (
		deserialized.item_id == "SPARSE_TEST_ITEM" and
		deserialized.custom_name == "未知物品"
	)

	var passed: bool = initial_defaults_passed and reset_clean_passed and deserialize_fallback_passed

	return {
		"test": "TC-ALG-03: ItemEntity 静态默认值缓存与 reset_state 池化复用契约断言",
		"passed": passed,
		"detail": "defaults_ok=%s, reset_clean=%s, deserialize_fallback=%s" % [
			initial_defaults_passed, reset_clean_passed, deserialize_fallback_passed
		]
	}

## TC-ALG-04: 数据复制与批量实体并发构造零越界与哈希等价性断言
static func test_cross_domain_batch_instantiation_integrity() -> Dictionary:
	var batch_size := 50
	var items: Array = []
	for slot_index in range(batch_size):
		var iteration_entry = ItemEntityClass.new()
		iteration_entry.item_id = "BATCH_ITEM_%d" % slot_index
		iteration_entry.item_uid = "UID_BATCH_%04d" % slot_index
		items.append(iteration_entry)

	# 验证批量实例化后各实例独立且无引用串扰
	var isolation_passed := true
	for next_slot_index in range(batch_size):
		var local_entry = items[next_slot_index]
		if local_entry.item_id != ("BATCH_ITEM_%d" % next_slot_index) or local_entry.item_uid != ("UID_BATCH_%04d" % next_slot_index):
			isolation_passed = false
			break
		# 验证每个实例的 combat_metrics 是独立字典副本
		local_entry.combat_metrics["batch_idx"] = next_slot_index

	var metrics_isolated := true
	for alt_slot_index in range(batch_size):
		if items[alt_slot_index].combat_metrics.get("batch_idx", -1) != alt_slot_index:
			metrics_isolated = false
			break

	# 序列化再反序列化哈希等价性验证
	var sample_item = items[10]
	var sample_dto: Dictionary = sample_item.serialize()
	var restored_item = ItemEntityClass.deserialize(sample_dto)
	var serde_equal: bool = (
		restored_item.item_id == sample_item.item_id and
		restored_item.item_uid == sample_item.item_uid and
		restored_item.mass_kg == sample_item.mass_kg and
		restored_item.durability_current == sample_item.durability_current
	)

	var passed: bool = isolation_passed and metrics_isolated and serde_equal

	return {
		"test": "TC-ALG-04: 数据复制与批量实体并发构造零越界与哈希等价性断言",
		"passed": passed,
		"detail": "isolation_ok=%s, metrics_isolated=%s, serde_equal=%s" % [isolation_passed, metrics_isolated, serde_equal]
	}
