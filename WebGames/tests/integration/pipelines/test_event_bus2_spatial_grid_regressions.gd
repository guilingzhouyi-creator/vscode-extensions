# ==============================================================================
# 模块归属: 测试体系 (Tests · Integration Pipelines)
# 文件路径: res://tests/integration/pipelines/test_event_bus2_spatial_grid_regressions.gd
# 架构定位: Spatial Hash Grid Slot Invalidation & Negative-Coordinate Regression Helper
# 依赖与触发: 触发方: TestEventBus2ZeroGCPipeline | 上游: backend/ | 下游: tests/reports/
# 职责说明: 提供 TC-EB2-22 与 TC-EB2-23 空间哈希网格回归用例，保持主流水线套件在 ELOC 预算内。
# 退出语义与设计依据: 返回标准化断言结果字典 | 设计依据: EventBus 2.0 空间网格回归验收
# ==============================================================================

## TestEventBus2SpatialGridRegressions：TC-EB2-22 与 TC-EB2-23 空间网格缓存失效及别名碰撞回归套件。
class_name TestEventBus2SpatialGridRegressions
extends RefCounted


## 验证成员变更、拓扑失效、线性回退、桶数溢出与清理会立即释放陈旧桶引用与去重索引。
static func test_grid_slot_invalidation_releases_retained_refs() -> Dictionary:
	var label := "TC-EB2-22: 缓存失效释放桶引用与去重索引"
	var grid := HeadlessSpatialHashGrid3D.new(16.0, 256.0)
	var hits: Array[int] = []
	var make_callback := func(token_id: int) -> Callable:
		return func(_packet: EventPacket) -> void: hits.append(token_id)

	for token_id in range(1, 81):
		grid.register_listener(token_id, Vector3(float(token_id * 16), 0.0, 0.0), 8.0, make_callback.call(token_id))
	var packet := EventPacket.new()

	# 填充 alpha 与 beta 两个热缓存槽（先写入 beta 再写入 alpha）
	grid.dispatch_spatial(Vector3(64.0, 0.0, 0.0), 32.0, packet)
	grid.dispatch_spatial(Vector3(640.0, 0.0, 0.0), 32.0, packet)
	var warm_alpha_buckets: int = grid._plan_alpha_buckets.size()
	var warm_beta_buckets: int = grid._plan_beta_buckets.size()
	var warm_alpha_dense: int = grid._plan_alpha_dense_indices.size()
	var warm_beta_dense: int = grid._plan_beta_dense_indices.size()

	# 成员变更（向已有桶新增监听器）仅立即释放去重索引，保留非空桶计划以加速重建
	grid.register_listener(9001, Vector3(48.0, 0.0, 0.0), 0.0, make_callback.call(9001))
	var mem_alpha_buckets: int = grid._plan_alpha_buckets.size()
	var mem_beta_buckets: int = grid._plan_beta_buckets.size()
	var mem_alpha_dense: int = grid._plan_alpha_dense_indices.size()
	var mem_beta_dense: int = grid._plan_beta_dense_indices.size()

	# 重放一次刷新去重索引并校验新成员 9001 命中顺序，再触发拓扑失效（创建独立远端空桶）
	hits.clear()
	grid.dispatch_spatial(Vector3(64.0, 0.0, 0.0), 32.0, packet)
	var rebuilt_beta_hits: Array[int] = hits.duplicate()
	grid.register_listener(9002, Vector3(4096.0, 4096.0, 4096.0), 0.0, make_callback.call(9002))
	var topo_alpha_buckets: int = grid._plan_alpha_buckets.size()
	var topo_beta_buckets: int = grid._plan_beta_buckets.size()
	var topo_alpha_dense: int = grid._plan_alpha_dense_indices.size()
	var topo_beta_dense: int = grid._plan_beta_dense_indices.size()
	var topo_epochs_reset: bool = grid._plan_alpha_epoch == 0 and grid._plan_beta_epoch == 0

	# 退化到 <= SMALL_LINEAR_THRESHOLD (64) 时立即释放全部分配缓存
	grid.dispatch_spatial(Vector3(64.0, 0.0, 0.0), 32.0, packet)
	for token_id in range(60, 81):
		grid.unregister_listener(token_id)
	grid.unregister_listener(9001)
	grid.unregister_listener(9002)
	var linear_fallback_cleared: bool = (
		grid.get_listener_count() <= HeadlessSpatialHashGrid3D.SMALL_LINEAR_THRESHOLD
		and grid._plan_alpha_buckets.is_empty()
		and grid._plan_beta_buckets.is_empty()
		and grid._plan_alpha_dense_indices.is_empty()
		and grid._plan_beta_dense_indices.is_empty()
	)
	grid.clear()
	var clear_released: bool = (
		grid._grid.is_empty()
		and grid._token_to_dense.is_empty()
		and grid._called_scratch.is_empty()
		and grid._plan_alpha_buckets.is_empty()
		and grid._plan_beta_buckets.is_empty()
		and grid._plan_alpha_dense_indices.is_empty()
		and grid._plan_beta_dense_indices.is_empty()
	)

	var passed: bool = (
		warm_alpha_buckets > 0
		and warm_beta_buckets > 0
		and warm_alpha_dense > 0
		and warm_beta_dense > 0
		and mem_alpha_buckets == warm_alpha_buckets
		and mem_beta_buckets == warm_beta_buckets
		and mem_alpha_dense == 0
		and mem_beta_dense == 0
		and rebuilt_beta_hits == [2, 3, 4, 9001, 5, 6]
		and topo_alpha_buckets == 0
		and topo_beta_buckets == 0
		and topo_alpha_dense == 0
		and topo_beta_dense == 0
		and topo_epochs_reset
		and linear_fallback_cleared
		and clear_released
	)
	return {
		"name": label,
		"test": label,
		"passed": passed,
		"message": "warm=(%d,%d,%d,%d) mem=(%d,%d,%d,%d) topo=(%d,%d,%d,%d) lin=%s clr=%s hits=%s" % [
			warm_alpha_buckets, warm_beta_buckets, warm_alpha_dense, warm_beta_dense,
			mem_alpha_buckets, mem_beta_buckets, mem_alpha_dense, mem_beta_dense,
			topo_alpha_buckets, topo_beta_buckets, topo_alpha_dense, topo_beta_dense,
			linear_fallback_cleared, clear_released, rebuilt_beta_hits
		]
	}


## 验证负坐标、哈希键值别名碰撞（(1,1,0) 与 (-1,-1,0) 同键）、宽 Z 跨越与重入增删精确语义。
static func test_negative_coords_hash_alias_and_reentry() -> Dictionary:
	var label := "TC-EB2-23: 负坐标别名碰撞与Z跨周期重入回归"
	var grid := HeadlessSpatialHashGrid3D.new(16.0, 256.0)
	var hits: Array[int] = []
	var make_cb := func(tid: int) -> Callable:
		return func(_pkt: EventPacket) -> void: hits.append(tid)

	# 注册 > SMALL_LINEAR_THRESHOLD (64) 个背景远端监听器以启用空间网格路径
	for idx in range(100, 170):
		grid.register_listener(idx, Vector3(float((idx - 100) * 64 + 1024), 512.0, -512.0), 0.0, make_cb.call(idx))

	# 单元格 (1,1,0) 与 (-1,-1,0) 哈希同为 88192194；必须按欧氏距离精确区分，且跨 Z 多格不重复触发
	grid.register_listener(1, Vector3(16.0, 16.0, 0.0), 4.0, make_cb.call(1))
	grid.register_listener(2, Vector3(-16.0, -16.0, 0.0), 4.0, make_cb.call(2))
	grid.register_listener(3, Vector3(-16.0, -16.0, -240.0), 20.0, make_cb.call(3))
	grid.register_listener(4, Vector3(-16.0, -16.0, 240.0), 20.0, make_cb.call(4))

	var packet := EventPacket.new()
	grid.dispatch_spatial(Vector3(16.0, 16.0, 0.0), 6.0, packet)
	var alias_pos_hits: Array[int] = hits.duplicate()
	hits.clear()

	grid.dispatch_spatial(Vector3(-16.0, -16.0, 0.0), 6.0, packet)
	var alias_neg_hits: Array[int] = hits.duplicate()
	hits.clear()

	# Z 跨周期 query: [-256, +256] 跨越 33 个 Z 单元格，覆盖 (-1,-1,-15) 到 (-1,-1,+15)
	grid.dispatch_spatial(Vector3(-16.0, -16.0, 0.0), 256.0, packet)
	var wide_z_hits: Array[int] = hits.duplicate()
	wide_z_hits.sort()
	hits.clear()

	# 重入动态增删：外层触发 5 时注销 2 并新增 6，内层应命中 5 与 6，随后后续派发保持最新拓扑
	var reentry_flag := {"done": false}
	var inner_hits: Array[int] = []
	grid.register_listener(5, Vector3(-16.0, -16.0, 2.0), 4.0, func(inner_pkt: EventPacket) -> void:
		hits.append(5)
		if not reentry_flag["done"]:
			reentry_flag["done"] = true
			grid.unregister_listener(2)
			grid.register_listener(6, Vector3(-16.0, -16.0, 3.0), 4.0, func(_p: EventPacket) -> void: inner_hits.append(6))
			grid.dispatch_spatial(Vector3(-16.0, -16.0, 0.0), 6.0, inner_pkt)
	)
	grid.dispatch_spatial(Vector3(-16.0, -16.0, 0.0), 6.0, packet)
	var outer_reentry_hits: Array[int] = hits.duplicate()
	hits.clear()
	grid.dispatch_spatial(Vector3(-16.0, -16.0, 0.0), 6.0, packet)
	var post_reentry_hits: Array[int] = hits.duplicate()
	post_reentry_hits.sort()
	grid.clear()

	var passed: bool = (
		alias_pos_hits == [1]
		and alias_neg_hits == [2]
		and wide_z_hits == [1, 2, 3, 4]
		and outer_reentry_hits == [2, 5, 5]
		and inner_hits == [6, 6]
		and post_reentry_hits == [5]
	)
	return {
		"name": label,
		"test": label,
		"passed": passed,
		"message": "pos=%s neg=%s wide=%s outer=%s inner=%s post=%s" % [
			alias_pos_hits, alias_neg_hits, wide_z_hits, outer_reentry_hits, inner_hits, post_reentry_hits
		]
	}
