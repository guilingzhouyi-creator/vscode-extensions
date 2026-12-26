# ==============================================================================
# 模块归属: 测试体系 (Tests · Infrastructure Unit Tests)
# 文件路径: res://tests/unit/infrastructure/test_resource_lifecycle_governance.gd
# 架构定位: Backend Infrastructure Unit Test Suite
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/infrastructure/ | 下游: tests/reports/
# 职责说明: 验证资源纳管、状态推进、安全销毁、批量释放、信号自动解绑、度量计算（TC-RM-01 ~ TC-RM-10）
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：资源生命周期治理与释放 (Resource Lifecycle Governance)
# ==============================================================================

## TestResourceLifecycleGovernance：验证资源纳管、状态推进、安全销毁、批量释放、信号自动解绑、度量计算（TC-RM-01 ~ TC-RM-10）
class_name TestResourceLifecycleGovernance extends RefCounted

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	var results: Array = []
	results.append(test_track_resource())
	results.append(test_state_machine_transitions())
	results.append(test_single_node_dispose())
	results.append(test_dispose_all())
	results.append(test_dispose_idempotency())
	results.append(test_scoped_subscriber_bind())
	results.append(test_scoped_subscriber_duplicate_bind())
	results.append(test_scoped_subscriber_manual_unbind())
	results.append(test_scoped_subscriber_clear())
	results.append(test_live_metrics())

	var all_passed: bool = true
	for case_outcome in results:
		if not bool(case_outcome.get("passed", false)):
			all_passed = false
			break
	return {
		"domain": "资源生命周期治理与释放",
		"all_passed": all_passed,
		"results": results
	}

## TC-RM-01: 资源管理器实例纳管
static func test_track_resource() -> Dictionary:
	var manager := ResourceLifecycleManager.new()
	var dummy_node := Control.new()
	var description_text := manager.track_resource("test_ctrl_1", dummy_node, ResourceLifecycleDescriptor.ResourceCategory.UI_CONTROL_NODE, "UnitTest")
	
	var passed: bool = (description_text != null) and (description_text.current_state == ResourceLifecycleDescriptor.LifecycleState.INITIALIZED) and (description_text.is_alive())
	dummy_node.free()
	return {
		"test": "TC-RM-01: 资源管理器实例纳管与描述符初始化",
		"passed": passed,
		"detail": "tracked state: %s" % (str(description_text.current_state) if description_text != null else "null")
	}

## TC-RM-02: 状态机流转合法性校验
static func test_state_machine_transitions() -> Dictionary:
	var manager := ResourceLifecycleManager.new()
	var dummy_object := RefCounted.new()
	var description_text := manager.track_resource("test_obj_2", dummy_object, ResourceLifecycleDescriptor.ResourceCategory.CUSTOM_OBJECT, "UnitTest")
	
	var first_token: bool = manager.mark_in_use("test_obj_2") # INITIALIZED -> IN_USE
	var second_token: bool = manager.mark_idle("test_obj_2")   # IN_USE -> IDLE
	var local_entry: bool = manager.mark_in_use("test_obj_2") # IDLE -> IN_USE
	var next_t4: bool = description_text.transition_to(ResourceLifecycleDescriptor.LifecycleState.INITIALIZED) # 非法逆流应被拒绝
	
	var passed: bool = first_token and second_token and local_entry and (not next_t4)
	return {
		"test": "TC-RM-02: 状态机流转合法性与逆流防御",
		"passed": passed,
		"detail": "t1=%s, t2=%s, t3=%s, invalid_t4=%s" % [first_token, second_token, local_entry, next_t4]
	}

## TC-RM-03: 单个节点安全销毁与物理回收
static func test_single_node_dispose() -> Dictionary:
	var manager := ResourceLifecycleManager.new()
	var node := Control.new()
	var parent := Control.new()
	parent.add_child(node)
	
	manager.track_resource("child_node_3", node, ResourceLifecycleDescriptor.ResourceCategory.UI_CONTROL_NODE, "ParentView")
	var disposed: bool = manager.dispose_resource("child_node_3")
	
	var passed: bool = disposed and (not is_instance_valid(node)) and (manager.get_descriptor("child_node_3") == null)
	parent.free()
	return {
		"test": "TC-RM-03: 单个节点安全销毁并脱离树",
		"passed": passed,
		"detail": "disposed=%s, node_alive=%s" % [disposed, is_instance_valid(node)]
	}

## TC-RM-04: 批量资源全量释放
static func test_dispose_all() -> Dictionary:
	var manager := ResourceLifecycleManager.new()
	for slot_index in range(5):
		var node_entry := Control.new()
		manager.track_resource("batch_node_%d" % slot_index, node_entry, ResourceLifecycleDescriptor.ResourceCategory.UI_CONTROL_NODE, "Batch")
	
	var freed: int = manager.dispose_all()
	var metrics: Dictionary = manager.get_live_metrics()
	var passed: bool = (freed == 5) and (int(metrics.get("total_tracked", -1)) == 0)
	return {
		"test": "TC-RM-04: 批量受控资源全量安全释放",
		"passed": passed,
		"detail": "freed=%d, total_remaining=%d" % [freed, int(metrics.get("total_tracked", -1))]
	}

## TC-RM-05: 重复释放幂等性防护
static func test_dispose_idempotency() -> Dictionary:
	var manager := ResourceLifecycleManager.new()
	var node := Control.new()
	manager.track_resource("idem_node_5", node, ResourceLifecycleDescriptor.ResourceCategory.UI_CONTROL_NODE, "Idem")
	
	var first_dispose: bool = manager.dispose_resource("idem_node_5")
	var second_dispose: bool = manager.dispose_resource("idem_node_5") # 再次销毁应返回 false，不抛出 Double Free
	
	var passed: bool = first_dispose and (not second_dispose)
	return {
		"test": "TC-RM-05: 重复释放幂等性防护与零崩溃",
		"passed": passed,
		"detail": "first=%s, second=%s" % [first_dispose, second_dispose]
	}

## TC-RM-06: 作用域订阅代理基础绑定
static func test_scoped_subscriber_bind() -> Dictionary:
	var subscriber := ScopedEventSubscriber.new()
	var node := Node.new()
	
	var sub_passed: bool = subscriber.subscribe(node.renamed, Callable(subscriber, "get_active_subscription_count"))
	var active_count: int = subscriber.get_active_subscription_count()
	
	var passed: bool = sub_passed and (active_count == 1) and node.renamed.is_connected(Callable(subscriber, "get_active_subscription_count"))
	subscriber.dispose()
	node.free()
	return {
		"test": "TC-RM-06: 作用域订阅代理基础绑定",
		"passed": passed,
		"detail": "sub_ok=%s, count=%d" % [sub_passed, active_count]
	}

## TC-RM-07: 作用域订阅代理重复绑定防御
static func test_scoped_subscriber_duplicate_bind() -> Dictionary:
	var subscriber := ScopedEventSubscriber.new()
	var node := Node.new()
	var completion_callable := Callable(subscriber, "get_active_subscription_count")
	
	var sub1: bool = subscriber.subscribe(node.renamed, completion_callable)
	var sub2: bool = subscriber.subscribe(node.renamed, completion_callable) # 重复绑定应被拒绝
	
	var passed: bool = sub1 and (not sub2) and (subscriber.get_active_subscription_count() == 1)
	subscriber.dispose()
	node.free()
	return {
		"test": "TC-RM-07: 作用域订阅代理重复绑定防御",
		"passed": passed,
		"detail": "sub1=%s, sub2=%s, count=%d" % [sub1, sub2, subscriber.get_active_subscription_count()]
	}

## TC-RM-08: 作用域订阅单项手动解绑
static func test_scoped_subscriber_manual_unbind() -> Dictionary:
	var subscriber := ScopedEventSubscriber.new()
	var node := Node.new()
	var completion_callable := Callable(subscriber, "get_active_subscription_count")
	
	subscriber.subscribe(node.renamed, completion_callable)
	var unsub_passed: bool = subscriber.unsubscribe_from(node.renamed, completion_callable)
	var is_still_connected: bool = node.renamed.is_connected(completion_callable)
	
	var passed: bool = unsub_passed and (not is_still_connected) and (subscriber.get_active_subscription_count() == 0)
	subscriber.dispose()
	node.free()
	return {
		"test": "TC-RM-08: 作用域订阅单项精确解绑",
		"passed": passed,
		"detail": "unsub_ok=%s, connected=%s" % [unsub_passed, is_still_connected]
	}

## TC-RM-09: 宿主析构自动全量断开
static func test_scoped_subscriber_clear() -> Dictionary:
	var subscriber := ScopedEventSubscriber.new()
	var node1 := Node.new()
	var node2 := Node.new()
	var cb1 := Callable(subscriber, "get_active_subscription_count")
	var cb2 := Callable(subscriber, "clear")
	
	subscriber.subscribe(node1.renamed, cb1)
	subscriber.subscribe(node2.renamed, cb2)
	
	var cleared_count: int = subscriber.clear()
	var passed: bool = (cleared_count == 2) and (subscriber.get_active_subscription_count() == 0) and (not node1.renamed.is_connected(cb1)) and (not node2.renamed.is_connected(cb2))
	
	node1.free()
	node2.free()
	return {
		"test": "TC-RM-09: 宿主析构自动批量解绑零闭包残留",
		"passed": passed,
		"detail": "cleared_cnt=%d, remaining=%d" % [cleared_count, subscriber.get_active_subscription_count()]
	}

## TC-RM-10: 存活资源度量指标正确性
static func test_live_metrics() -> Dictionary:
	var manager := ResourceLifecycleManager.new()
	var first_node := Control.new()
	var second_node := Control.new()
	var obj1 := RefCounted.new()
	
	manager.track_resource("m_ctrl_1", first_node, ResourceLifecycleDescriptor.ResourceCategory.UI_CONTROL_NODE, "ViewA")
	manager.track_resource("m_ctrl_2", second_node, ResourceLifecycleDescriptor.ResourceCategory.UI_CONTROL_NODE, "ViewB")
	manager.track_resource("m_custom_1", obj1, ResourceLifecycleDescriptor.ResourceCategory.CUSTOM_OBJECT, "Service")
	
	var metrics: Dictionary = manager.get_live_metrics()
	var passed: bool = (int(metrics.get("total_tracked", 0)) == 3) and (int(metrics.get("active_ui_nodes", 0)) == 2) and (int(metrics.get("active_other_resources", 0)) == 1)
	
	manager.dispose_all()
	return {
		"test": "TC-RM-10: 存活受控资源度量分类统计准确性",
		"passed": passed,
		"detail": "metrics: %s" % str(metrics)
	}
