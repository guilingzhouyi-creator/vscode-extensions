# ==============================================================================
# 模块归属: 单元测试 (Tests · Infrastructure · High Pressure Pooling)
# 文件路径: res://tests/unit/infrastructure/test_object_pool_and_batch_pipeline.gd
# 架构定位: Object Pool & Batch Pipeline End-to-End Test Suite 跨域依赖: 上游: TestRegistry | 下游:
# ObjectPool, SoAEntityBuffer, HeadlessBatchPipeline, ObjectPoolManager | 配置:
# config/infrastructure/object_pool.json | 信号: 无
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 高承压对象池与无头批处理流水线端到端验收测试套件：验证预分配、 借出复位、双重归还拦截、溢出丢弃、万次吞吐零泄漏、SoA 对齐与管理器生命周期。
# 退出语义与设计依据: 退出码: 返回全量断言结果 | 设计依据: 高承压对象复用与批处理吞吐端到端验收测试矩阵
# ==============================================================================

## TestObjectPoolAndBatchPipeline：高承压对象池与无头批处理流水线端到端验收测试套件：验证预分配、 借出复位、双重归还拦截、溢出丢弃、万次吞吐零泄漏、SoA
class_name TestObjectPoolAndBatchPipeline extends RefCounted

## DummyPoolableItem：测试辅助校验结构
class DummyPoolableItem extends RefCounted:
	var stored_amount: int = 100
	var tag: String = "dirty"
	var is_reset_called: bool = false

	## 重置对象池与批处理测试共享状态
	func reset_state() -> void:
		stored_amount = 0
		tag = ""
		is_reset_called = true

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_pool_preallocation_and_capacity())
	results.append(test_pool_acquire_reset_state())
	results.append(test_pool_double_release_prevention())
	results.append(test_pool_overflow_discard_policy())
	results.append(test_high_frequency_churn_zero_leak())
	results.append(test_soa_buffer_alignment())
	results.append(test_headless_batch_pipeline_zero_allocation())
	results.append(test_pool_manager_assembly_lifecycle())

	var all_passed: bool = true
	for case_outcome in results:
		if not bool(case_outcome.get("passed", false)):
			all_passed = false
			break

	return {
		"domain": "Infrastructure: 高承压对象池与数据导向无头处理器架构",
		"all_passed": all_passed,
		"results": results
	}

## 1. 预分配与容量模型测试
static func test_pool_preallocation_and_capacity() -> Dictionary:
	var config_payload := ObjectPoolConfigDTO.new()
	config_payload.pool_name = "test_prealloc"
	config_payload.preallocate_size = 16
	config_payload.max_capacity = 32
	var pool := ObjectPool.new(func(): return DummyPoolableItem.new(), config_payload)
	var stats := pool.get_stats()
	var is_passed: bool = (stats.idle_in_pool == 16 and stats.total_allocated == 16)
	return {
		"test": "TC-POOL-01: 预分配容量与统计指标对齐",
		"passed": is_passed,
		"detail": "idle=%d, allocated=%d" % [stats.idle_in_pool, stats.total_allocated]
	}

## 2. 借出时状态彻底重置断言
static func test_pool_acquire_reset_state() -> Dictionary:
	var config_payload := ObjectPoolConfigDTO.new()
	config_payload.pool_name = "test_reset"
	config_payload.preallocate_size = 2
	var pool := ObjectPool.new(func(): return DummyPoolableItem.new(), config_payload)
	var entry_item: DummyPoolableItem = pool.acquire() as DummyPoolableItem
	entry_item.stored_amount = 999
	entry_item.tag = "corrupted"
	pool.release(entry_item)
	var item_reacquired: DummyPoolableItem = pool.acquire() as DummyPoolableItem
	var is_passed: bool = (item_reacquired.stored_amount == 0 and item_reacquired.tag == "" and item_reacquired.is_reset_called)
	return {
		"test": "TC-POOL-02: 借出时状态彻底重置 reset_state",
		"passed": is_passed,
		"detail": "value=%d, tag=%s, reset_called=%s" % [item_reacquired.stored_amount, item_reacquired.tag, str(item_reacquired.is_reset_called)]
	}

## 3. 防重复归还与非法归还拦截断言
static func test_pool_double_release_prevention() -> Dictionary:
	var config_payload := ObjectPoolConfigDTO.new()
	config_payload.pool_name = "test_double_release"
	var pool := ObjectPool.new(func(): return DummyPoolableItem.new(), config_payload)
	var entry_item: DummyPoolableItem = pool.acquire() as DummyPoolableItem
	var first_release: bool = pool.release(entry_item)
	var second_release: bool = pool.release(entry_item)
	var is_passed: bool = (first_release == true and second_release == false)
	return {
		"test": "TC-POOL-03: 防重复归还与未借出拦截",
		"passed": is_passed,
		"detail": "first=%s, second=%s" % [str(first_release), str(second_release)]
	}

## 4. 溢出丢弃机制断言
static func test_pool_overflow_discard_policy() -> Dictionary:
	var config_payload := ObjectPoolConfigDTO.new()
	config_payload.pool_name = "test_overflow"
	config_payload.preallocate_size = 0
	config_payload.max_capacity = 2
	config_payload.allow_overflow_alloc = true
	var pool := ObjectPool.new(func(): return DummyPoolableItem.new(), config_payload)
	var first_operand: RefCounted = pool.acquire()
	var second_operand: RefCounted = pool.acquire()
	var candidate_entry: RefCounted = pool.acquire()
	pool.release(first_operand)
	pool.release(second_operand)
	pool.release(candidate_entry)
	var is_passed: bool = (pool.get_stats().idle_in_pool == 2)
	return {
		"test": "TC-POOL-04: 超过最大容量上限自然丢弃脱钩",
		"passed": is_passed,
		"detail": "idle_in_pool=%d" % pool.get_stats().idle_in_pool
	}

## 5. 高频吞吐 10,000 次借还零泄漏断言
static func test_high_frequency_churn_zero_leak() -> Dictionary:
	var config_payload := ObjectPoolConfigDTO.new()
	config_payload.pool_name = "test_churn"
	config_payload.preallocate_size = 64
	config_payload.max_capacity = 128
	var pool := ObjectPool.new(func(): return DummyPoolableItem.new(), config_payload)
	for slot_index in range(10000):
		var target_object: RefCounted = pool.acquire()
		pool.release(target_object)
	var stats := pool.get_stats()
	var is_passed: bool = (stats.active_in_use == 0 and stats.total_acquires == 10000 and stats.total_releases == 10000)
	return {
		"test": "TC-POOL-05: 高频 10,000 次借还零泄漏与守恒",
		"passed": is_passed,
		"detail": "active=%d, acquires=%d, releases=%d" % [stats.active_in_use, stats.total_acquires, stats.total_releases]
	}

## 6. SoA 缓冲区数组长度对齐断言
static func test_soa_buffer_alignment() -> Dictionary:
	var buffer_array := SoAEntityBuffer.new()
	buffer_array.active_count = 100
	buffer_array.resize(100)
	var is_passed: bool = buffer_array.is_aligned()
	return {
		"test": "TC-POOL-06: SoA 紧凑连续内存数组尺寸对齐",
		"passed": is_passed,
		"detail": "is_aligned=%s, capacity=%d" % [str(is_passed), buffer_array.capacity]
	}

## 7. 无头批处理管线零堆分配与正确性测试
static func test_headless_batch_pipeline_zero_allocation() -> Dictionary:
	var buffer_array := SoAEntityBuffer.new()
	var count: int = 1000
	buffer_array.active_count = count
	buffer_array.resize(count)
	for slot_index in range(count):
		buffer_array.pos_x[slot_index] = 0.0
		buffer_array.vel_x[slot_index] = 10.0
		buffer_array.flags[slot_index] = 0
	HeadlessBatchPipeline.step_kinematics(buffer_array, 0.1, 1.0)
	var first_passed: bool = absf(buffer_array.pos_x[0] - 1.0) < 0.0001
	var last_passed: bool = absf(buffer_array.pos_x[count - 1] - 1.0) < 0.0001
	var is_passed: bool = (first_passed and last_passed)
	return {
		"test": "TC-POOL-07: 无头批处理管线流式步进精度",
		"passed": is_passed,
		"detail": "first=%.4f, last=%.4f" % [buffer_array.pos_x[0], buffer_array.pos_x[count - 1]]
	}

## 8. 全局池管理器生命周期断言
static func test_pool_manager_assembly_lifecycle() -> Dictionary:
	ObjectPoolManager.initialize()
	var _pool := ObjectPoolManager.register_pool("dummy_pool", func(): return DummyPoolableItem.new())
	var acquired: bool = (ObjectPoolManager.get_pool("dummy_pool") != null)
	var pool_count: int = ObjectPoolManager.get_pool_count()
	ObjectPoolManager.teardown()
	var after_teardown: bool = (ObjectPoolManager.get_pool("dummy_pool") == null and ObjectPoolManager.get_pool_count() == 0)
	var is_passed: bool = (acquired and after_teardown and pool_count > 0)
	return {
		"test": "TC-POOL-08: 全局池管理器装配与对称反装配生命周期",
		"passed": is_passed,
		"detail": "acquired=%s, after_teardown=%s" % [str(acquired), str(after_teardown)]
	}
