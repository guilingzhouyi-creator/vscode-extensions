# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_event_bus2_zero_gc_pipeline.gd
# 架构定位: End-to-End Integration Test Pipeline
# 依赖与触发: 触发方: TestRegistry / test_runner | 上游: backend/, frontend/ | 下游: tests/reports/
# 职责说明: 验证新一代分发中枢的高性能、池化守恒、空间精确裁剪与因果时序一致性（18项断言）。
# 退出语义与设计依据: 退出码: 返回 all_passed 与断言列表字典 | 设计依据: 单元测试：新一代EventBus 2.0空间分发与零GC流水线验收套件
# ==============================================================================

## TestEventBus2ZeroGCPipeline：验证新一代分发中枢的高性能、池化守恒、空间精确裁剪与因果时序一致性（18项断言）。
class_name TestEventBus2ZeroGCPipeline
extends TestCase

const SpatialGridRegressions := preload("res://tests/integration/pipelines/test_event_bus2_spatial_grid_regressions.gd")

static var _test_subscriptions: Array[EventBusSubscriptionToken] = []

static func _track_subscription(token: EventBusSubscriptionToken) -> EventBusSubscriptionToken:
	if token != null:
		_test_subscriptions.append(token)
	return token

static func _release_test_subscriptions() -> void:
	for token in _test_subscriptions:
		if token.is_active:
			token.unbind()
		token.callback = Callable()
		token.bus = null
	_test_subscriptions.clear()

## 执行本测试套件全量用例并返回聚合结果字典
static func run_all_tests() -> Dictionary:
	_release_test_subscriptions()
	var results: Array[Dictionary] = []
	results.append(_test_event_pool_zero_deep_copy_conservation())
	results.append(_test_spatial_hash_grid_aoi_zero_wakeup())
	results.append(_test_dispatch_now_strict_causal_inlining())
	results.append(_test_enqueue_frame_ping_pong_batch_flush())
	results.append(_test_category_bitmask_orthogonal_isolation())
	results.append(_test_subscription_token_lifecycle())
	results.append(_test_config_driven_cell_size_and_limits())
	results.append(_test_spatial_listener_motion_migration())
	results.append(_test_reentrancy_circuit_breaker())
	results.append(_test_iteration_safety_under_concurrent_modification())
	results.append(_test_2d_projection_and_headless_routing())
	results.append(_test_headless_presentation_api_control_without_models())
	results.append(_test_high_throughput_100k_burst_ops())
	results.append(_test_dense_spatial_1000_entity_burst())
	results.append(_test_ring_buffer_saturation_and_drop_metrics())
	results.append(_test_dead_spatial_listener_auto_eviction())
	results.append(_test_config_driven_channel_resolution())
	results.append(_test_dynamic_channel_isolation_and_mask_routing())
	results.append(_test_soa_spatial_linear_hash_parity())
	results.append(_test_ordered_grid_box_replay())
	results.append(_test_grid_box_two_slot_dedup_and_adversarial_parity())
	results.append(SpatialGridRegressions.test_grid_slot_invalidation_releases_retained_refs())
	results.append(SpatialGridRegressions.test_negative_coords_hash_alias_and_reentry())
	_release_test_subscriptions()

	return TestCase.pack_results("新一代EventBus 2.0空间分发测试套件", results)

# ---- 1. 池化守恒与零深拷贝 ----
static func _test_event_pool_zero_deep_copy_conservation() -> Dictionary:
	var tname := "TC-EB2-01: 池化守恒与防双重归还"
	var pool := EventPool.new(512)
	var primer := pool.borrow()
	pool.recycle(primer)
	var init_free: int = pool.get_free_count()
	var iterations: int = 100000
	for slot_index in range(iterations):
		var event_packet: EventPacket = pool.borrow()
		event_packet.channel_id = EventChannelDefinition.SYSTEM_HEARTBEAT_TICK
		event_packet.category_mask = EventCategoryMask.SYSTEM_TELEMETRY
		event_packet.payload_data = {"tick": slot_index}
		pool.recycle(event_packet)
	if pool.get_free_count() != init_free:
		return {"name": tname, "test": tname, "passed": false, "message": "借还失衡 free=%d" % pool.get_free_count()}
	if pool.get_borrowed_count() != 0:
		return {"name": tname, "test": tname, "passed": false, "message": "借出残留 borrowed=%d" % pool.get_borrowed_count()}
	var single := pool.borrow()
	if not pool.recycle(single):
		return {"name": tname, "test": tname, "passed": false, "message": "正常借还应返回 true"}
	if pool.recycle(single):
		return {"name": tname, "test": tname, "passed": false, "message": "重复归还应被拒绝并返回 false"}
	return {"name": tname, "test": tname, "passed": true, "message": "100,000 次借还守恒，防双重归还生效"}

# ---- 2. 空间精确裁剪（Inv-EB4-2） ----
static func _test_spatial_hash_grid_aoi_zero_wakeup() -> Dictionary:
	var tname := "TC-EB2-02: 空间精确裁剪与半影外零唤醒"
	var grid := HeadlessSpatialHashGrid3D.new(16.0)
	var near := {"n": 0}
	var far := {"n": 0}
	grid.register_listener(1, Vector3(10, 0, 10), 15.0, func(_path_entry: EventPacket) -> void: near["n"] += 1)
	grid.register_listener(2, Vector3(500, 0, 500), 15.0, func(_next_path_entry: EventPacket) -> void: far["n"] += 1)

	var event_packet := EventPacket.new()
	event_packet.channel_id = EventChannelDefinition.SPATIAL_EXPLOSION_IMPACT
	event_packet.category_mask = EventCategoryMask.SPATIAL_VFX
	event_packet.set_spatial_header(Vector3(12, 0, 12), 20.0)
	grid.dispatch_packet(event_packet)

	if near["n"] != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "近邻应精确唤醒 1 次，实际 %d" % near["n"]}
	if far["n"] != 0:
		return {"name": tname, "test": tname, "passed": false, "message": "远端必须 0 唤醒，实际 %d" % far["n"]}
	return {"name": tname, "test": tname, "passed": true, "message": "半径+欧氏精确裁剪，远端零唤醒"}

# ---- 3. dispatch_now 同步因果 ----
static func _test_dispatch_now_strict_causal_inlining() -> Dictionary:
	var tname := "TC-EB2-03: dispatch_now 严格同步因果强一致"
	var bus := EventBusCore.new()
	var state := {"player_hp": 100}
	var token := _track_subscription(bus.subscribe(EventChannelDefinition.COMBAT_HIT_RESOLVED, EventCategoryMask.CORE_STATE,
		func(_event_packet: EventPacket) -> void: state["player_hp"] -= 35)
	)
	var event_packet := bus.borrow_packet(EventChannelDefinition.COMBAT_HIT_RESOLVED, EventCategoryMask.CORE_STATE, {"damage": 35})
	bus.dispatch_now(event_packet)
	bus.recycle_packet(event_packet)
	var is_passed: bool = (int(state["player_hp"]) == 65)
	token.unbind()
	if not is_passed:
		return {"name": tname, "test": tname, "passed": false, "message": "同步因果漂移，当前HP=%d" % int(state["player_hp"])}
	return {"name": tname, "test": tname, "passed": true, "message": "dispatch_now 返回时状态已结算"}

# ---- 4. 帧级合批 FIFO + 自动回收 ----
static func _test_enqueue_frame_ping_pong_batch_flush() -> Dictionary:
	var tname := "TC-EB2-04: 帧级合批 FIFO 保持与自动回收"
	var bus := EventBusCore.new()
	var received: Array[int] = []
	_track_subscription(bus.subscribe(EventChannelDefinition.HUD_WALLET_MUTATED, EventCategoryMask.SPATIAL_VFX,
		func(event_packet: EventPacket) -> void: received.append(int((event_packet.payload_data as Dictionary).get("seq", -1))))
	)
	var bus_pool := bus.get_pool()
	var warmup: Array[EventPacket] = []
	for slot_index in range(10):
		warmup.append(bus_pool.borrow())
	for path_entry in warmup:
		bus_pool.recycle(path_entry)
	var init_free: int = bus_pool.get_free_count()
	for next_slot_index in range(10):
		var next_event_packet := bus.borrow_packet(EventChannelDefinition.HUD_WALLET_MUTATED, EventCategoryMask.SPATIAL_VFX, {"seq": next_slot_index})
		if not bus.enqueue_frame(next_event_packet):
			return {"name": tname, "test": tname, "passed": false, "message": "入队失败"}
	if received.size() != 0:
		return {"name": tname, "test": tname, "passed": false, "message": "flush 前不应分发"}
	bus.flush_frame_events()
	if received.size() != 10:
		return {"name": tname, "test": tname, "passed": false, "message": "清算数量不符，实际 %d" % received.size()}
	for alt_slot_index in range(10):
		if received[alt_slot_index] != alt_slot_index:
			return {"name": tname, "test": tname, "passed": false, "message": "FIFO 乱序"}
	if bus_pool.get_free_count() != init_free:
		return {"name": tname, "test": tname, "passed": false, "message": "帧清算未自动回收事件包 free=%d init=%d" % [bus_pool.get_free_count(), init_free]}
	return {"name": tname, "test": tname, "passed": true, "message": "帧合批 FIFO 保持且自动回收"}

# ---- 5. 正交位掩码隔离 ----
static func _test_category_bitmask_orthogonal_isolation() -> Dictionary:
	var tname := "TC-EB2-05: 五类正交二进制位掩码隔离"
	var bus := EventBusCore.new()
	var state_candidate := {"n": 0}
	var audio_candidate := {"n": 0}
	var token_state := _track_subscription(bus.subscribe(EventChannelDefinition.COMBAT_HIT_RESOLVED, EventCategoryMask.CORE_STATE,
		func(_path_entry: EventPacket) -> void: state_candidate["n"] += 1)
	)
	var token_audio := _track_subscription(bus.subscribe(EventChannelDefinition.COMBAT_HIT_RESOLVED, EventCategoryMask.SPATIAL_AUDIO,
		func(_next_path_entry: EventPacket) -> void: audio_candidate["n"] += 1)
	)
	var event_packet := bus.borrow_packet(EventChannelDefinition.COMBAT_HIT_RESOLVED, EventCategoryMask.SPATIAL_AUDIO, {})
	bus.dispatch_now(event_packet)
	bus.recycle_packet(event_packet)
	token_state.unbind()
	token_audio.unbind()
	if state_candidate["n"] != 0 or audio_candidate["n"] != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "位掩码隔离失效 state=%d audio=%d" % [state_candidate["n"], audio_candidate["n"]]}
	return {"name": tname, "test": tname, "passed": true, "message": "正交位掩码隔离通过"}

# ---- 6. 订阅令牌幂等解绑 ----
static func _test_subscription_token_lifecycle() -> Dictionary:
	var tname := "TC-EB2-06: 订阅令牌生命周期与幂等解绑"
	var bus := EventBusCore.new()
	var counter := {"n": 0}
	var token := _track_subscription(bus.subscribe(EventChannelDefinition.SYSTEM_HEARTBEAT_TICK, EventCategoryMask.SYSTEM_TELEMETRY,
		func(_path_entry: EventPacket) -> void: counter["n"] += 1)
	)
	var packet_first := bus.borrow_packet(EventChannelDefinition.SYSTEM_HEARTBEAT_TICK, EventCategoryMask.SYSTEM_TELEMETRY, {})
	bus.dispatch_now(packet_first)
	bus.recycle_packet(packet_first)
	if counter["n"] != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "解绑前未触发 count=%d" % counter["n"]}
	if not token.unbind():
		return {"name": tname, "test": tname, "passed": false, "message": "首次解绑应返回 true"}
	if token.unbind():
		return {"name": tname, "test": tname, "passed": false, "message": "重复解绑应返回 false"}
	var packet_second := bus.borrow_packet(EventChannelDefinition.SYSTEM_HEARTBEAT_TICK, EventCategoryMask.SYSTEM_TELEMETRY, {})
	bus.dispatch_now(packet_second)
	bus.recycle_packet(packet_second)
	if counter["n"] != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "解绑后仍触发 count=%d" % counter["n"]}
	return {"name": tname, "test": tname, "passed": true, "message": "订阅令牌幂等解绑验证通过"}

# ---- 7. 配置驱动与下限防御 ----
static func _test_config_driven_cell_size_and_limits() -> Dictionary:
	var tname := "TC-EB2-07: 全量配置驱动与安全下限防御"
	var bus := EventBusCore.new()
	bus.initialize_from_config()
	if bus.get_spatial_cell_size() <= 0.0:
		return {"name": tname, "test": tname, "passed": false, "message": "网格尺寸解析异常"}
	if bus.get_frame_buffer_capacity() <= 0:
		return {"name": tname, "test": tname, "passed": false, "message": "缓冲容量解析异常"}
	if bus.get_max_dispatch_depth() <= 0:
		return {"name": tname, "test": tname, "passed": false, "message": "熔断深度解析异常"}
	return {"name": tname, "test": tname, "passed": true, "message": "配置驱动与下限防御通过"}

# ---- 8. 动态跨格迁移 ----
static func _test_spatial_listener_motion_migration() -> Dictionary:
	var tname := "TC-EB2-08: 空间实体位移跨桶原子迁移"
	var grid := HeadlessSpatialHashGrid3D.new(16.0)
	var counter := {"n": 0}
	var completion_callable := func(_path_entry: EventPacket) -> void: counter["n"] += 1
	grid.register_listener(99, Vector3(5, 0, 5), 10.0, completion_callable)
	grid.update_listener_position(99, Vector3(100, 0, 100), 10.0, completion_callable)

	var path_old := EventPacket.new()
	path_old.set_spatial_header(Vector3(5, 0, 5), 10.0)
	grid.dispatch_packet(path_old)
	if counter["n"] != 0:
		return {"name": tname, "test": tname, "passed": false, "message": "旧位置幽灵唤醒"}

	var path_new := EventPacket.new()
	path_new.set_spatial_header(Vector3(102, 0, 102), 10.0)
	grid.dispatch_packet(path_new)
	if counter["n"] != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "新位置未精确唤醒"}
	return {"name": tname, "test": tname, "passed": true, "message": "跨格迁移零幽灵唤醒通过"}

# ---- 9. 重入熔断（经 ErrorReporter，进程不崩溃） ----
static func _test_reentrancy_circuit_breaker() -> Dictionary:
	var tname := "TC-EB2-09: 递归重入断路器熔断保护"
	var bus := EventBusCore.new()
	var depth := {"d": 0}
	var recursive_callback: Callable
	recursive_callback = func(_event_packet: EventPacket) -> void:
		depth["d"] += 1
		if depth["d"] < 64:
			var loop := bus.borrow_packet(0x0999, EventCategoryMask.CORE_STATE, {})
			bus.dispatch_now(loop)
			bus.recycle_packet(loop)
	_track_subscription(bus.subscribe(0x0999, EventCategoryMask.CORE_STATE, recursive_callback))
	var start := bus.borrow_packet(0x0999, EventCategoryMask.CORE_STATE, {})
	bus.dispatch_now(start)
	bus.recycle_packet(start)
	if depth["d"] > bus.get_max_dispatch_depth():
		return {"name": tname, "test": tname, "passed": false, "message": "熔断失效，深度 %d" % depth["d"]}
	return {"name": tname, "test": tname, "passed": true, "message": "重入熔断安全拦截"}

# ---- 10. 遍历中动态解绑安全 ----
static func _test_iteration_safety_under_concurrent_modification() -> Dictionary:
	var tname := "TC-EB2-10: 遍历分发中动态修改与解绑安全"
	var bus := EventBusCore.new()
	var order: Array[int] = []
	var token_holder: Array = [null]
	var token1 := _track_subscription(bus.subscribe(0x0888, EventCategoryMask.CORE_STATE, func(_path_entry: EventPacket) -> void:
		order.append(1)
		if token_holder[0] != null:
			(token_holder[0] as EventBusSubscriptionToken).unbind()
	))
	token_holder[0] = token1
	_track_subscription(bus.subscribe(0x0888, EventCategoryMask.CORE_STATE, func(_next_path_entry: EventPacket) -> void: order.append(2)))

	var event_packet := bus.borrow_packet(0x0888, EventCategoryMask.CORE_STATE, {})
	bus.dispatch_now(event_packet)
	bus.recycle_packet(event_packet)
	if order != [1, 2]:
		return {"name": tname, "test": tname, "passed": false, "message": "回调内解绑导致跳项: %s" % str(order)}
	order.clear()
	var pkt2 := bus.borrow_packet(0x0888, EventCategoryMask.CORE_STATE, {})
	bus.dispatch_now(pkt2)
	bus.recycle_packet(pkt2)
	if order != [2]:
		return {"name": tname, "test": tname, "passed": false, "message": "已解绑监听器残留: %s" % str(order)}
	return {"name": tname, "test": tname, "passed": true, "message": "遍历中解绑零跳项通过"}

# ---- 11. 2D 投影与无头路由 ----
static func _test_2d_projection_and_headless_routing() -> Dictionary:
	var tname := "TC-EB2-11: 2D/2.5D 平面投影坐标映射路由"
	var bus := EventBusCore.new()
	var counter := {"n": 0}
	_track_subscription(bus.on_spatial_2d(Vector2(100, 200), 20.0, func(_path_entry: EventPacket) -> void: counter["n"] += 1))

	var path_near := bus.borrow_packet(EventChannelDefinition.SPATIAL_COLLISION_CONTACT, EventCategoryMask.SPATIAL_VFX, {})
	bus.dispatch_spatial_2d(path_near, Vector2(105, 205), 20.0)
	bus.recycle_packet(path_near)
	if counter["n"] != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "2D 近邻未唤醒"}

	var path_far := bus.borrow_packet(EventChannelDefinition.SPATIAL_COLLISION_CONTACT, EventCategoryMask.SPATIAL_VFX, {})
	bus.dispatch_spatial_2d(path_far, Vector2(1000, 2000), 20.0)
	bus.recycle_packet(path_far)
	if counter["n"] != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "2D 远端误唤醒"}
	return {"name": tname, "test": tname, "passed": true, "message": "2D 投影与空间裁剪通过"}

# ---- 12. 无模型表现适配流程 ----
static func _test_headless_presentation_api_control_without_models() -> Dictionary:
	var tname := "TC-EB2-12: 无模型纯 API 表现解耦控制流程"
	var mock := HeadlessPresentationMockAdapter.new()
	mock.on_entity_spawned("HERO_01", Vector3(10, 0, 10))
	if not mock.spawned_entities.has("HERO_01"):
		return {"name": tname, "test": tname, "passed": false, "message": "实体生成未捕获"}
	mock.on_entity_moved("HERO_01", Vector3(15, 0, 15), 1.57)
	if mock.spawned_entities["HERO_01"] != Vector3(15, 0, 15):
		return {"name": tname, "test": tname, "passed": false, "message": "位移未同步"}
	var cue := VisualCueDTO.new()
	cue.cue_token = VisualCueDTO.CueToken.ATTACK_SLASH_HEAVY
	cue.anchor = VisualCueDTO.AnchorPoint.PRIMARY_HAND
	cue.intensity = 1.5
	mock.on_visual_cue("HERO_01", cue)
	if mock.recorded_cues.size() != 1 or mock.recorded_cues[0]["token"] != VisualCueDTO.CueToken.ATTACK_SLASH_HEAVY:
		return {"name": tname, "test": tname, "passed": false, "message": "视觉意图传递失真"}
	mock.on_entity_despawned("HERO_01")
	if mock.spawned_entities.has("HERO_01"):
		return {"name": tname, "test": tname, "passed": false, "message": "注销未清空"}
	return {"name": tname, "test": tname, "passed": true, "message": "无模型纯 API 控制流程验证通过"}

# ---- 13. 100,000次高频因果派发吞吐与遥测指标验证 ----
static func _test_high_throughput_100k_burst_ops() -> Dictionary:
	var tname := "TC-EB2-13: 100,000次高频因果派发吞吐与遥测指标验证"
	var bus := EventBusCore.new()
	bus.initialize_from_config()
	var counter := {"n": 0}
	var token := _track_subscription(bus.subscribe(EventChannelDefinition.SYSTEM_HEARTBEAT_TICK, EventCategoryMask.SYSTEM_TELEMETRY,
		func(_path_entry: EventPacket) -> void: counter["n"] += 1
	))
	for slot_index in range(100000):
		var event_packet := bus.borrow_packet(EventChannelDefinition.SYSTEM_HEARTBEAT_TICK, EventCategoryMask.SYSTEM_TELEMETRY, {"i": slot_index})
		bus.dispatch_now(event_packet)
		bus.recycle_packet(event_packet)
	token.unbind()
	var metrics := bus.get_metrics_snapshot()
	if counter["n"] != 100000:
		return {"name": tname, "test": tname, "passed": false, "message": "派发次数不匹配 actual=%d" % counter["n"]}
	if metrics["dispatched_count"] != 100000:
		return {"name": tname, "test": tname, "passed": false, "message": "指标计数异常 dispatched=%d" % metrics["dispatched_count"]}
	if metrics["pool_borrowed"] != 0:
		return {"name": tname, "test": tname, "passed": false, "message": "对象池存在借出残留: %d" % metrics["pool_borrowed"]}
	return {"name": tname, "test": tname, "passed": true, "message": "100,000次高频因果派发零泄漏且遥测指标精确"}

# ---- 14. 1000实体高密度空间聚合与无开方距离平方裁剪 ----
static func _test_dense_spatial_1000_entity_burst() -> Dictionary:
	var tname := "TC-EB2-14: 1000实体高密度空间聚合与无开方距离平方裁剪"
	var bus := EventBusCore.new()
	var woken := {"count": 0}
	var completion_callable := func(_path_entry: EventPacket) -> void:
		woken["count"] += 1
	# 在中心点 (50, 0, 50) 周围 20m 范围内密集注册 1000 个实体
	for slot_index in range(1000):
		var angle: float = (float(slot_index) / 1000.0) * TAU
		var case_outcome: float = float(slot_index % 20)
		var position := Vector3(50.0 + cos(angle) * case_outcome, 0.0, 50.0 + sin(angle) * case_outcome)
		_track_subscription(bus.on_spatial(position, 2.0, completion_callable))
	# 在 (50, 0, 50) 触发半径 25m 的爆炸（应全量覆盖这 1000 个实体）
	var event_packet := bus.borrow_packet(EventChannelDefinition.SPATIAL_EXPLOSION_IMPACT, EventCategoryMask.SPATIAL_VFX)
	var hit_count := bus.dispatch_spatial(event_packet, Vector3(50.0, 0.0, 50.0), 25.0)
	bus.recycle_packet(event_packet)
	if hit_count != 1000 or woken["count"] != 1000:
		return {"name": tname, "test": tname, "passed": false, "message": "高密度空间裁剪失真 hit=%d woken=%d" % [hit_count, woken["count"]]}
	# 在远离中心点 (500, 0, 500) 触发半径 10m 的爆炸（半影外必须 0 唤醒）
	var packet_far := bus.borrow_packet(EventChannelDefinition.SPATIAL_EXPLOSION_IMPACT, EventCategoryMask.SPATIAL_VFX)
	var hit_far := bus.dispatch_spatial(packet_far, Vector3(500.0, 0.0, 500.0), 10.0)
	bus.recycle_packet(packet_far)
	if hit_far != 0 or woken["count"] != 1000:
		return {"name": tname, "test": tname, "passed": false, "message": "半影外存在幽灵唤醒 far_hit=%d" % hit_far}
	return {"name": tname, "test": tname, "passed": true, "message": "1000高密度实体无开方距离平方裁剪 100% 精确"}

# ---- 15. 环形缓冲饱和背压与丢弃遥测验证 ----
static func _test_ring_buffer_saturation_and_drop_metrics() -> Dictionary:
	var tname := "TC-EB2-15: 环形缓冲饱和背压与丢弃遥测验证"
	var bus := EventBusCore.new()
	bus.initialize_from_config()
	var capacity: int = bus.get_frame_buffer_capacity()
	# 连续入队超过容量的事件（cap + 50 个）
	for slot_index in range(capacity + 50):
		var event_packet := bus.borrow_packet(EventChannelDefinition.SPATIAL_AUDIO_PLAY, EventCategoryMask.SPATIAL_AUDIO, {"i": slot_index})
		bus.enqueue_frame(event_packet)
	var metrics := bus.get_metrics_snapshot()
	if metrics["dropped_count"] != 50:
		return {"name": tname, "test": tname, "passed": false, "message": "丢弃计数不符合 expected=50 actual=%d" % metrics["dropped_count"]}
	var flushed := bus.flush_frame_events()
	if flushed != capacity:
		return {"name": tname, "test": tname, "passed": false, "message": "清算数量应等于容量 expected=%d actual=%d" % [capacity, flushed]}
	if bus.get_pool().get_borrowed_count() != 0:
		return {"name": tname, "test": tname, "passed": false, "message": "溢出事件回收残留 borrowed=%d" % bus.get_pool().get_borrowed_count()}
	return {"name": tname, "test": tname, "passed": true, "message": "环形缓冲饱和背压与丢弃自动回收零残留"}

# ---- 16. 死亡空间监听器惰性清理剔除验证 ----
static func _test_dead_spatial_listener_auto_eviction() -> Dictionary:
	var tname := "TC-EB2-16: 死亡空间监听器惰性清理剔除验证"
	var grid := HeadlessSpatialHashGrid3D.new(16.0)
	var dummy := RefCounted.new()
	var valid_called := {"n": 0}
	var valid_callback := func(_path_entry: EventPacket) -> void: valid_called["n"] += 1
	grid.register_listener(1, Vector3(0, 0, 0), 10.0, valid_callback)
	grid.register_listener(2, Vector3(0, 0, 0), 10.0, Callable(dummy, "get_instance_id"))
	if grid.get_listener_count() != 2:
		return {"name": tname, "test": tname, "passed": false, "message": "初始注册数异常"}
	dummy = null
	var event_packet := EventPacket.new()
	event_packet.set_spatial_header(Vector3(0, 0, 0), 10.0)
	grid.dispatch_packet(event_packet)
	if grid.get_listener_count() != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "死亡监听器未自动清理 remaining=%d" % grid.get_listener_count()}
	if valid_called["n"] != 1:
		return {"name": tname, "test": tname, "passed": false, "message": "有效监听器未正常触发"}
	return {"name": tname, "test": tname, "passed": true, "message": "死亡空间监听器惰性清理剔除机制生效"}

# ---- 17. 配置驱动全域信道动态解析与快速派发 ----
static func _test_config_driven_channel_resolution() -> Dictionary:
	var tname := "TC-EB2-17: 配置驱动全域信道动态解析与快速派发"
	var bus := EventBusCore.new()
	bus.initialize_from_config()
	var channel_auth := bus.resolve_channel_id("account.registered")
	if channel_auth != EventChannelDefinition.AUTH_REGISTERED:
		return {"name": tname, "test": tname, "passed": false, "message": "account.registered 解析错误"}
	var channel_hud := bus.resolve_channel_id("world_state.snapshot_published")
	if channel_hud != EventChannelDefinition.HUD_STATUS_SNAPSHOT:
		return {"name": tname, "test": tname, "passed": false, "message": "world_state.snapshot_published 解析错误"}
	var received := {"hit": false}
	var session_token := _track_subscription(bus.on_channel("account.registered", func(_path_entry: EventPacket) -> void:
		received["hit"] = true
	))
	bus.emit_domain_event("account.registered", {"user": "hero"})
	session_token.unbind()
	if not received["hit"]:
		return {"name": tname, "test": tname, "passed": false, "message": "字符串信道广播未命中订阅"}
	return {"name": tname, "test": tname, "passed": true, "message": "配置驱动全域信道动态解析与广播机制验证"}

# ---- 18. 动态命名信道隔离与配置掩码路由校验 ----
static func _test_dynamic_channel_isolation_and_mask_routing() -> Dictionary:
	var tname := "TC-EB2-18: 动态命名信道隔离与配置掩码路由校验"
	var bus := EventBusCore.new()
	bus.initialize_from_config()
	var dynamic_alpha := bus.resolve_channel_id("mod_custom.alpha")
	var dynamic_beta := bus.resolve_channel_id("mod_custom.beta")
	if dynamic_alpha < EventBusCore.DYNAMIC_CHANNEL_ID_BASE or dynamic_alpha == dynamic_beta or dynamic_alpha == EventChannelDefinition.DOMAIN_EVENT_GENERIC:
		return {"name": tname, "test": tname, "passed": false, "message": "动态信道分配冲突 alpha=%d beta=%d" % [dynamic_alpha, dynamic_beta]}
	if bus.resolve_channel_id("mod_custom.alpha") != dynamic_alpha or bus.resolve_channel_name(dynamic_alpha) != "mod_custom.alpha":
		return {"name": tname, "test": tname, "passed": false, "message": "动态信道双向映射不稳定"}

	var alpha_hits := {"n": 0}
	var beta_hits := {"n": 0}
	var observed_mask := {"mask": 0, "is_domain": false}
	var token_alpha := _track_subscription(bus.on_channel("mod_custom.alpha", func(_path_entry: EventPacket) -> void: alpha_hits["n"] += 1))
	var token_beta := _track_subscription(bus.on_channel("mod_custom.beta", func(_next_path_entry: EventPacket) -> void: beta_hits["n"] += 1))
	var token_life := _track_subscription(bus.on_channel("lifecycle.teardown_completed", func(event_packet: EventPacket) -> void:
		observed_mask["mask"] = event_packet.category_mask
		observed_mask["is_domain"] = event_packet.is_domain_event
	))
	bus.emit_domain_event("mod_custom.alpha", {"v": 1})
	bus.emit_domain_event("lifecycle.teardown_completed", {"category_key": "lifecycle"})
	token_alpha.unbind()
	token_beta.unbind()
	token_life.unbind()

	if alpha_hits["n"] != 1 or beta_hits["n"] != 0:
		return {"name": tname, "test": tname, "passed": false, "message": "动态信道交叉串扰 alpha=%d beta=%d" % [alpha_hits["n"], beta_hits["n"]]}
	if int(observed_mask["mask"]) != EventCategoryMask.CORE_STATE or not bool(observed_mask["is_domain"]):
		return {"name": tname, "test": tname, "passed": false, "message": "配置分类掩码未对齐 mask=%d" % int(observed_mask["mask"])}
	return {"name": tname, "test": tname, "passed": true, "message": "动态命名信道独立隔离且按配置分类掩码直投"}

# ---- 19. SoA 线性与哈希网格跃迁等价性及交换删除守恒 ----
static func _test_soa_spatial_linear_hash_parity() -> Dictionary:
	var test_label := "TC-EB2-19: SoA 线性/哈希混合空间索引与 swap-remove 守恒"
	var grid := HeadlessSpatialHashGrid3D.new(16.0, 256.0)
	var hit_ids: Array[int] = []
	var make_callback := func(slot_index: int) -> Callable:
		return func(_event_packet: EventPacket) -> void: hit_ids.append(slot_index)

	for entity_index in range(80):
		grid.register_listener(1000 + entity_index, Vector3(float(entity_index * 2), 0.0, 0.0), 10.0, make_callback.call(entity_index))
	grid.unregister_listener(1000)
	grid.unregister_listener(1040)
	grid.unregister_listener(1079)

	var test_packet := EventPacket.new()
	var hash_dispatched: int = grid.dispatch_spatial(Vector3(10.0, 0.0, 0.0), 6.0, test_packet)
	var has_removed_zero: bool = hit_ids.has(0)
	var has_expected_neighbor: bool = hit_ids.has(5)
	if hash_dispatched <= 0 or has_removed_zero or not has_expected_neighbor:
		return {"name": test_label, "test": test_label, "passed": false, "message": "混合索引/删除错乱 hits=%s" % str(hit_ids)}

	for drop_index in range(60, 79):
		grid.unregister_listener(1000 + drop_index)
	hit_ids.clear()
	var linear_dispatched: int = grid.dispatch_spatial(Vector3(10.0, 0.0, 0.0), 6.0, test_packet)
	if linear_dispatched <= 0 or hit_ids.has(0) or not hit_ids.has(5):
		return {"name": test_label, "test": test_label, "passed": false, "message": "回落线性扫描不一致 hits=%s" % str(hit_ids)}
	return {"name": test_label, "test": test_label, "passed": true, "message": "SoA 线性<->哈希自动跃迁及 swap-remove 一致"}


## 验证非空桶回放的顺序、实时桶成员与结构失效。
static func _test_ordered_grid_box_replay() -> Dictionary:
	var label := "有序格盒回放与桶失效"
	var grid := HeadlessSpatialHashGrid3D.new(16.0, 256.0)
	var hits: Array[int] = []
	var make_callback := func(token_id: int) -> Callable:
		return func(_packet: EventPacket) -> void: hits.append(token_id)
	for token_id in range(100, 165):
		grid.register_listener(token_id, Vector3(1024, 0, 0), 0.0, make_callback.call(token_id))
	grid.register_listener(2, Vector3(16, 0, 0), 0.0, make_callback.call(2))
	grid.register_listener(1, Vector3(-16, 0, 0), 0.0, make_callback.call(1))
	var packet := EventPacket.new()
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var cold: Array[int] = hits.duplicate()
	hits.clear()
	grid.register_listener(3, Vector3(16, 0, 0), 0.0, make_callback.call(3))
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var replay: Array[int] = hits.duplicate()
	hits.clear()
	grid.unregister_listener(1)
	grid.register_listener(4, Vector3(-32, 0, 0), 0.0, make_callback.call(4))
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var passed: bool = cold == [1, 2] and replay == [1, 2, 3] and hits == [4, 2, 3]
	return {"name": label, "test": label, "passed": passed, "message": "cold=%s replay=%s updated=%s" % [cold, replay, hits]}


## 验证双槽位去重回放、成员变更、死亡清理、重入安全、NaN 与超大盒回退语义。
static func _test_grid_box_two_slot_dedup_and_adversarial_parity() -> Dictionary:
	var label := "TC-EB2-21: 双槽位格盒去重回放与边界重入语义"
	var grid := HeadlessSpatialHashGrid3D.new(16.0, 256.0)
	var hits: Array[int] = []
	var reentrant_hits: Array[int] = []
	var reenter_flag := {"done": false}
	var make_callback := func(token_id: int) -> Callable:
		return func(_packet: EventPacket) -> void: hits.append(token_id)

	for token_id in range(100, 170):
		grid.register_listener(token_id, Vector3(1024.0 + float(token_id), 0.0, 0.0), 0.0, make_callback.call(token_id))
	# 跨越多个格网的多实体与共享桶：验证首次出现顺序、双槽位交替命中与成员增删失效
	grid.register_listener(1, Vector3(0.0, 0.0, 0.0), 12.0, make_callback.call(1))
	grid.register_listener(2, Vector3(18.0, 0.0, 0.0), 12.0, make_callback.call(2))
	grid.register_listener(3, Vector3(128.0, 0.0, 0.0), 8.0, make_callback.call(3))
	grid.register_listener(4, Vector3(140.0, 0.0, 0.0), 8.0, make_callback.call(4))
	# 构造显式哈希碰撞: (19349663, 0, 0) 与 (0, 0, 0) 同键（19349663 * 73856093 与 0？不，x=0,y=73856093 与 x=19349663,y=0 互消后均与 (0,0,0) 等价：先测纯碰撞单元对）
	grid.register_listener(5, Vector3(19349663.0 * 16.0, 0.0, 0.0), 0.0, make_callback.call(5))
	grid.register_listener(6, Vector3(0.0, 73856093.0 * 16.0, 0.0), 0.0, make_callback.call(6))

	var dead_holder := RefCounted.new()
	grid.register_listener(7, Vector3(4.0, 0.0, 0.0), 4.0, Callable(dead_holder, "get_reference_count").unbind(1))

	var packet := EventPacket.new()
	# 交替查询 Box A (origin=0, R=32) 与 Box B (origin=128, R=32)，覆盖双槽位命中与二次去重回放
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var first_box_a: Array[int] = hits.duplicate()
	hits.clear()
	grid.dispatch_spatial(Vector3(128.0, 0.0, 0.0), 32.0, packet)
	var first_box_b: Array[int] = hits.duplicate()
	hits.clear()
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var replay_box_a: Array[int] = hits.duplicate()
	hits.clear()
	grid.dispatch_spatial(Vector3(128.0, 0.0, 0.0), 32.0, packet)
	var replay_box_b: Array[int] = hits.duplicate()
	hits.clear()

	# 触发死亡监听器清理：先失效引用，再在缓存命中下触发清理并验证后续回放不再命中 7
	var count_before_dead: int = grid.get_listener_count()
	dead_holder = null
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var after_dead_first: Array[int] = hits.duplicate()
	var count_after_dead: int = grid.get_listener_count()
	hits.clear()
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var after_dead_second: Array[int] = hits.duplicate()
	hits.clear()

	# 验证大半径 (R=256 => 33x33x33 > 4096 格) 与 NaN/极端坐标回退一致
	var large_hits: int = grid.dispatch_spatial(Vector3.ZERO, 256.0, packet)
	hits.clear()
	var nan_pos_hits: int = grid.dispatch_spatial(Vector3(NAN, 0.0, 0.0), 32.0, packet)
	var nan_rad_hits: int = grid.dispatch_spatial(Vector3.ZERO, NAN, packet)
	var far_hits: int = grid.dispatch_spatial(Vector3(1e12, 0.0, 0.0), 32.0, packet)
	hits.clear()

	# 验证回调内重入派发与动态注销安全：
	# 外层按桶序收集 [1, 8, 2]，执行 8 时注销 2 并触发内层派发 [1, 8]（此时 8 仍在网格），随后完成外层 2，
	# 第二次派发时仅余 1 与 8 命中（reentrant_hits 累计三次 8）。
	grid.register_listener(8, Vector3(0.0, 0.0, 0.0), 4.0, func(inner_packet: EventPacket) -> void:
		reentrant_hits.append(8)
		if not reenter_flag["done"]:
			reenter_flag["done"] = true
			grid.unregister_listener(2)
			grid.dispatch_spatial(Vector3.ZERO, 32.0, inner_packet)
	)
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var post_reentry_outer: Array[int] = hits.duplicate()
	hits.clear()
	grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var post_reentry_next: Array[int] = hits.duplicate()

	# 验证超过 MAX_PLAN_BUCKETS (4096 非空桶) 溢出放弃录制时不会污染已有缓存槽位
	var overflow_grid := HeadlessSpatialHashGrid3D.new(16.0, 256.0)
	var overflow_hits: Array[int] = []
	var make_overflow_cb := func(token_id: int) -> Callable:
		return func(_inner_packet: EventPacket) -> void: overflow_hits.append(token_id)
	# 在Box C (origin=2000, R=136 => 18x18x18=5832格 <=36000) 内预填充 >4096 个独立非空桶
	var next_tid: int = 1000
	for ox in range(17):
		for oy in range(17):
			for oz in range(16):
				if next_tid - 1000 < 4150:
					overflow_grid.register_listener(next_tid, Vector3(2000.0 + float(ox) * 16.0, float(oy) * 16.0, float(oz) * 16.0), 0.0, make_overflow_cb.call(next_tid))
					next_tid += 1
	overflow_grid.register_listener(1, Vector3(0.0, 0.0, 0.0), 8.0, make_overflow_cb.call(1))
	overflow_grid.register_listener(2, Vector3(128.0, 0.0, 0.0), 8.0, make_overflow_cb.call(2))
	# 1. 填充 alpha (Box A: origin=0, R=32) 与 beta (Box B: origin=128, R=32)
	overflow_grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	overflow_grid.dispatch_spatial(Vector3(128.0, 0.0, 0.0), 32.0, packet)
	overflow_hits.clear()
	# 2. 查询 Box C 触发 >4096 非空桶溢出并回退不缓存（write_to_alpha 选中 alpha）
	overflow_grid.dispatch_spatial(Vector3(2128.0, 128.0, 120.0), 136.0, packet)
	overflow_hits.clear()
	# 3. 往 Box A 已有桶增加新监听器使 _membership_epoch 递增但 _topology_epoch 不变，再回查 Box A
	overflow_grid.register_listener(3, Vector3(0.0, 0.0, 0.0), 8.0, make_overflow_cb.call(3))
	overflow_grid.dispatch_spatial(Vector3.ZERO, 32.0, packet)
	var after_overflow_a: Array[int] = overflow_hits.duplicate()
	overflow_grid.clear()
	grid.clear()

	var passed: bool = (
		first_box_a == [1, 2]
		and replay_box_a == [1, 2]
		and first_box_b == [3, 4]
		and replay_box_b == [3, 4]
		and after_dead_first == [1, 2]
		and after_dead_second == [1, 2]
		and count_before_dead == 77
		and count_after_dead == 76
		and large_hits == 4
		and nan_pos_hits == 0
		and nan_rad_hits == 4
		and far_hits == 0
		and reentrant_hits == [8, 8, 8]
		and post_reentry_outer == [1, 1, 2]
		and post_reentry_next == [1]
		and after_overflow_a == [1, 3]
	)
	return {
		"name": label,
		"test": label,
		"passed": passed,
		"message": "a=%s/%s b=%s/%s dead=%s/%s large=%d nan=(%d,%d) far=%d re=%s/%s/%s ov=%s" % [
			first_box_a, replay_box_a, first_box_b, replay_box_b, after_dead_first, after_dead_second,
			large_hits, nan_pos_hits, nan_rad_hits, far_hits, reentrant_hits, post_reentry_outer, post_reentry_next, after_overflow_a
		]
	}
