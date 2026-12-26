# ==============================================================================
# 模块归属: 基础设施层 (Infrastructure · EventBus)
# 文件路径: res://backend/infrastructure/event_bus/headless_spatial_hash_grid_3d.gd
# 架构定位: Event Broker / Decoupling Foundation
# 依赖与触发: 上游: 全域 47 业务域服务、GM追缴、网络层 | 下游: EventChannel, EventSubscriberToken
# 配置与信号: 配置 config/infrastructure/event_bus_config.json | 信号: 全域领域事件中心分发
# 职责说明: 事件总线三维空间格网，基于结构化连续数组（SoA）与单元格桶映射为视觉线索空间裁剪提供快速距离测算。
# 退出语义与设计依据: 事件总线空间裁剪解耦规范 / 前后端通信隔离契约
# ==============================================================================

## HeadlessSpatialHashGrid3D：无头三维空间哈希格网
class_name HeadlessSpatialHashGrid3D
extends RefCounted

const DEFAULT_CELL_SIZE: float = 16.0
const DEFAULT_MAX_DISPATCH_RADIUS: float = 256.0
const MIN_SPATIAL_VALUE: float = 1.0
const MAX_POOLED_CELL_BUCKETS: int = 256
const SMALL_LINEAR_THRESHOLD: int = 64
const MIN_PLAN_CELL_COUNT: int = 16
const MAX_PLAN_SCAN_CELLS: int = 36000
const MAX_PLAN_BUCKETS: int = 4096
const HASH_PRIME_X: int = 73856093
const HASH_PRIME_Y: int = 19349663
const HASH_PRIME_Z: int = 83492791

var _cell_size: float = DEFAULT_CELL_SIZE
var _max_dispatch_radius: float = DEFAULT_MAX_DISPATCH_RADIUS # 派发半径钳制上限（防超大半径立方遍历冻结总线）
var _grid: Dictionary = {} # cell_key(int) -> Array[int]（存储 token_id，零嵌套字典包装）
var _topology_epoch: int = 1
var _membership_epoch: int = 1
var _plan_alpha_epoch: int = 0
var _plan_alpha_min_cell: Vector3i = Vector3i.ZERO
var _plan_alpha_max_cell: Vector3i = Vector3i.ZERO
var _plan_alpha_buckets: Array = []
var _plan_alpha_token_epoch: int = 0
var _plan_alpha_dense_indices: PackedInt32Array = PackedInt32Array()
var _plan_beta_epoch: int = 0
var _plan_beta_min_cell: Vector3i = Vector3i.ZERO
var _plan_beta_max_cell: Vector3i = Vector3i.ZERO
var _plan_beta_buckets: Array = []
var _plan_beta_token_epoch: int = 0
var _plan_beta_dense_indices: PackedInt32Array = PackedInt32Array()
var _plan_most_recent_alpha: bool = true
var _token_to_dense: Dictionary = {} # token_id(int) -> dense_index(int)
var _dense_tokens: PackedInt32Array = PackedInt32Array()
var _dense_positions: PackedVector3Array = PackedVector3Array()
var _dense_radii: PackedFloat32Array = PackedFloat32Array()
var _dense_callbacks: Array[Callable] = []
var _called_scratch: Dictionary = {} # 去重字典复用（非重入路径零堆分配）
var _targets_scratch: Array = [] # 派发目标暂存复用（遍历隔离防跳项，零堆分配）
var _dead_tokens_scratch: Array = [] # 死亡监听器回收暂存复用（零堆分配）
var _free_cell_buckets: Array = [] # 空闲单元格数组池，避免增删监听器触发瞬态堆分配
var _spatial_reentrancy: int = 0 # 空间派发重入计数（回调内再派发时回退局部容器保正确性）

## 初始化三维空间哈希格网（钳制最小单元格尺寸与派发半径上限）
func _init(cell_size: float = DEFAULT_CELL_SIZE, max_dispatch_radius: float = DEFAULT_MAX_DISPATCH_RADIUS) -> void:
	_cell_size = maxf(MIN_SPATIAL_VALUE, cell_size)
	_max_dispatch_radius = maxf(MIN_SPATIAL_VALUE, max_dispatch_radius)

## 立即清空指定缓存槽的去重稠密索引缓冲
func _clear_slot_dense_indices(is_slot_alpha: bool) -> void:
	if is_slot_alpha:
		_plan_alpha_token_epoch = 0
		if not _plan_alpha_dense_indices.is_empty():
			_plan_alpha_dense_indices.clear()
	else:
		_plan_beta_token_epoch = 0
		if not _plan_beta_dense_indices.is_empty():
			_plan_beta_dense_indices.clear()

## 立即清空双槽位桶引用与去重索引缓存，防止拓扑失效或退化后长期持有陈旧引用
func _clear_plan_slot_caches() -> void:
	if not _plan_alpha_buckets.is_empty():
		_plan_alpha_buckets.clear()
	if not _plan_beta_buckets.is_empty():
		_plan_beta_buckets.clear()
	_clear_slot_dense_indices(true)
	_clear_slot_dense_indices(false)
	_plan_alpha_epoch = 0
	_plan_beta_epoch = 0

## 递增桶拓扑代际以在空桶创建或移除时失效并立即释放非空桶缓存
func _invalidate_topology() -> void:
	_topology_epoch += 1
	if _plan_alpha_epoch != 0 or _plan_beta_epoch != 0:
		_clear_plan_slot_caches()
	if _topology_epoch >= 0x7FFFFFFF:
		_topology_epoch = 1

## 递增成员与稠密索引代际以在增删监听器时立即释放失效去重索引缓存
func _invalidate_membership() -> void:
	_membership_epoch += 1
	if _dense_tokens.size() <= SMALL_LINEAR_THRESHOLD:
		if _plan_alpha_epoch != 0 or _plan_beta_epoch != 0:
			_clear_plan_slot_caches()
	else:
		if _plan_alpha_token_epoch != 0:
			_clear_slot_dense_indices(true)
		if _plan_beta_token_epoch != 0:
			_clear_slot_dense_indices(false)
	if _membership_epoch >= 0x7FFFFFFF:
		_membership_epoch = 1

## 计算中心点偏移后的三维空间格网边界索引
func _compute_cell_bound(center: Vector3, signed_offset: float) -> Vector3i:
	return Vector3i(
		int(floor((center.x + signed_offset) / _cell_size)),
		int(floor((center.y + signed_offset) / _cell_size)),
		int(floor((center.z + signed_offset) / _cell_size))
	)

## 从池中借出并清空空闲单元格令牌数组
func _acquire_cell_bucket() -> Array[int]:
	if _free_cell_buckets.is_empty():
		var created: Array[int] = []
		return created
	var bucket: Array[int] = _free_cell_buckets.pop_back()
	bucket.clear()
	return bucket

## 将监听器令牌插入指定 (x, y) 的 Z 轴区间空间桶
func _insert_token_z_span(xy_hash: int, min_z: int, max_z: int, token_id: int) -> void:
	for cell_z in range(min_z, max_z + 1):
		var cell_hash: int = xy_hash ^ (cell_z * HASH_PRIME_Z)
		var bucket: Variant = _grid.get(cell_hash, null)
		if bucket == null:
			var created_bucket: Array[int] = _acquire_cell_bucket()
			created_bucket.append(token_id)
			_grid[cell_hash] = created_bucket
			_invalidate_topology()
		else:
			(bucket as Array[int]).append(token_id)

## 将监听器令牌插入指定整数格盒覆盖的全部空间桶
func _insert_token_box(min_cell: Vector3i, max_cell: Vector3i, token_id: int) -> void:
	for cell_x in range(min_cell.x, max_cell.x + 1):
		var x_hash: int = cell_x * HASH_PRIME_X
		for cell_y in range(min_cell.y, max_cell.y + 1):
			_insert_token_z_span(x_hash ^ (cell_y * HASH_PRIME_Y), min_cell.z, max_cell.z, token_id)

## 从指定 (x, y) 的 Z 轴区间格网桶中批量移除令牌并回收空桶
func _remove_token_z_span(xy_hash: int, min_z: int, max_z: int, token_id: int) -> void:
	for cell_z in range(min_z, max_z + 1):
		var cell_hash: int = xy_hash ^ (cell_z * HASH_PRIME_Z)
		var bucket_variant: Variant = _grid.get(cell_hash, null)
		if bucket_variant == null:
			continue
		var cell_tokens: Array[int] = bucket_variant
		for entry_index in range(cell_tokens.size() - 1, -1, -1):
			if cell_tokens[entry_index] == token_id:
				cell_tokens.remove_at(entry_index)
		if cell_tokens.is_empty():
			_grid.erase(cell_hash)
			_invalidate_topology()
			if _free_cell_buckets.size() < MAX_POOLED_CELL_BUCKETS:
				_free_cell_buckets.append(cell_tokens)

## 从指定整数格盒覆盖的空间桶批量移除令牌并回收空桶
func _remove_token_box(min_cell: Vector3i, max_cell: Vector3i, token_id: int) -> void:
	for cell_x in range(min_cell.x, max_cell.x + 1):
		var x_hash: int = cell_x * HASH_PRIME_X
		for cell_y in range(min_cell.y, max_cell.y + 1):
			_remove_token_z_span(x_hash ^ (cell_y * HASH_PRIME_Y), min_cell.z, max_cell.z, token_id)

## 在空间哈希网格中注册三维局部侦听器
func register_listener(token_id: int, center: Vector3, radius: float, callback: Callable) -> void:
	if _token_to_dense.has(token_id):
		unregister_listener(token_id)
	var clamped_radius: float = maxf(0.0, radius)
	var dense_index: int = _dense_tokens.size()
	_token_to_dense[token_id] = dense_index
	_dense_tokens.append(token_id)
	_dense_positions.append(center)
	_dense_radii.append(clamped_radius)
	_dense_callbacks.append(callback)
	_invalidate_membership()

	var min_cell: Vector3i = _compute_cell_bound(center, -clamped_radius)
	var max_cell: Vector3i = _compute_cell_bound(center, clamped_radius)
	_insert_token_box(min_cell, max_cell, token_id)

## 在空间哈希网格中注册二维局部侦听器
func register_listener_2d(token_id: int, center_2d: Vector2, radius: float, callback: Callable, is_isometric_xz: bool = false) -> void:
	var position_3d: Vector3 = Vector3(center_2d.x, 0.0, center_2d.y) if is_isometric_xz else Vector3(center_2d.x, center_2d.y, 0.0)
	register_listener(token_id, position_3d, radius, callback)

## 更新侦听器在空间网格中的空间坐标位置
func update_listener_position(token_id: int, new_center: Vector3, radius: float, callback: Callable) -> void:
	unregister_listener(token_id)
	register_listener(token_id, new_center, radius, callback)

## 以 swap-and-pop 方式从 SoA 稠密数组中 O(1) 删除指定槽位
func _swap_remove_dense_slot(dense_index: int, token_id: int) -> void:
	var last_index: int = _dense_tokens.size() - 1
	if dense_index != last_index:
		var swapped_token: int = _dense_tokens[last_index]
		_dense_tokens[dense_index] = swapped_token
		_dense_positions[dense_index] = _dense_positions[last_index]
		_dense_radii[dense_index] = _dense_radii[last_index]
		_dense_callbacks[dense_index] = _dense_callbacks[last_index]
		_token_to_dense[swapped_token] = dense_index
	_dense_tokens.remove_at(last_index)
	_dense_positions.remove_at(last_index)
	_dense_radii.remove_at(last_index)
	_dense_callbacks.remove_at(last_index)
	_token_to_dense.erase(token_id)

## 从空间网格中注销指定令牌的侦听器
func unregister_listener(token_id: int) -> void:
	var dense_variant: Variant = _token_to_dense.get(token_id, null)
	if dense_variant == null:
		return
	var dense_index: int = int(dense_variant)
	var center: Vector3 = _dense_positions[dense_index]
	var clamped_radius: float = _dense_radii[dense_index]
	_swap_remove_dense_slot(dense_index, token_id)
	_invalidate_membership()
	var min_cell: Vector3i = _compute_cell_bound(center, -clamped_radius)
	var max_cell: Vector3i = _compute_cell_bound(center, clamped_radius)
	_remove_token_box(min_cell, max_cell, token_id)

## 小基数快路径：线性遍历稠密 SoA 数组收集距离命中目标与失效令牌
func _collect_linear_targets(
	origin: Vector3,
	query_radius: float,
	targets: Array,
	dead_tokens: Array
) -> void:
	var count: int = _dense_tokens.size()
	for dense_index in range(count):
		var combined_radius: float = query_radius + _dense_radii[dense_index]
		if origin.distance_squared_to(_dense_positions[dense_index]) <= combined_radius * combined_radius:
			var callback: Callable = _dense_callbacks[dense_index]
			if callback.is_valid():
				targets.append(callback)
			else:
				dead_tokens.append(_dense_tokens[dense_index])

## 复用已去重的首次出现稠密索引序列完成回调有效性校验与距离过滤
func _collect_dedup_targets(
	dedup_dense_indices: PackedInt32Array,
	origin: Vector3,
	query_radius: float,
	targets: Array,
	dead_tokens: Array
) -> void:
	for dense_index in dedup_dense_indices:
		var callback: Callable = _dense_callbacks[dense_index]
		if not callback.is_valid():
			dead_tokens.append(_dense_tokens[dense_index])
			continue
		var combined_radius: float = query_radius + _dense_radii[dense_index]
		if origin.distance_squared_to(_dense_positions[dense_index]) <= combined_radius * combined_radius:
			targets.append(callback)

## 扫描单个格网桶内的监听器令牌，去重并按欧氏距离平方筛选命中目标
func _collect_cell_targets(
	cell_tokens: Array[int],
	origin: Vector3,
	query_radius: float,
	called_tokens: Dictionary,
	targets: Array,
	dead_tokens: Array,
	dense_slot_target: int
) -> void:
	for token_id in cell_tokens:
		if called_tokens.has(token_id):
			continue
		var dense_variant: Variant = _token_to_dense.get(token_id, null)
		if dense_variant == null:
			continue
		called_tokens[token_id] = true
		var dense_index: int = int(dense_variant)
		if dense_slot_target == 1:
			_plan_alpha_dense_indices.append(dense_index)
		elif dense_slot_target == 2:
			_plan_beta_dense_indices.append(dense_index)
		var callback: Callable = _dense_callbacks[dense_index]
		if not callback.is_valid():
			dead_tokens.append(token_id)
			continue
		var combined_radius: float = query_radius + _dense_radii[dense_index]
		if origin.distance_squared_to(_dense_positions[dense_index]) <= combined_radius * combined_radius:
			targets.append(callback)

## 回放指定缓存槽（成员代际一致时直走去重索引，否则回退桶数组并重建索引）
func _replay_cached_slot(
	is_slot_alpha: bool,
	origin: Vector3,
	query_radius: float,
	called_tokens: Dictionary,
	targets: Array,
	dead_tokens: Array
) -> void:
	_plan_most_recent_alpha = is_slot_alpha
	var cached_buckets: Array = _plan_alpha_buckets if is_slot_alpha else _plan_beta_buckets
	if _spatial_reentrancy > 1:
		for bucket_item in cached_buckets:
			_collect_cell_targets(bucket_item, origin, query_radius, called_tokens, targets, dead_tokens, 0)
		return
	var token_epoch: int = _plan_alpha_token_epoch if is_slot_alpha else _plan_beta_token_epoch
	if token_epoch == _membership_epoch:
		var dedup_indices: PackedInt32Array = _plan_alpha_dense_indices if is_slot_alpha else _plan_beta_dense_indices
		_collect_dedup_targets(dedup_indices, origin, query_radius, targets, dead_tokens)
		return
	var dense_slot_target: int = 1 if is_slot_alpha else 2
	_clear_slot_dense_indices(is_slot_alpha)
	for bucket_item in cached_buckets:
		_collect_cell_targets(bucket_item, origin, query_radius, called_tokens, targets, dead_tokens, dense_slot_target)
	if is_slot_alpha:
		_plan_alpha_token_epoch = _membership_epoch
	else:
		_plan_beta_token_epoch = _membership_epoch

## 检查查询盒是否允许写入二级槽位缓存并准备接收数组
func _should_record_box_plan(min_cell: Vector3i, max_cell: Vector3i) -> bool:
	var span_x: int = max_cell.x - min_cell.x + 1
	var span_y: int = max_cell.y - min_cell.y + 1
	var span_z: int = max_cell.z - min_cell.z + 1
	if mini(span_x, mini(span_y, span_z)) <= 0 or maxi(span_x, maxi(span_y, span_z)) > MAX_PLAN_SCAN_CELLS:
		return false
	var cell_count: int = span_x * span_y * span_z
	return cell_count >= MIN_PLAN_CELL_COUNT and cell_count <= MAX_PLAN_SCAN_CELLS

## 扫描单个 X-Y 切片沿 Z 轴区间的空间桶并按需记录到缓存槽
func _scan_grid_z_span(
	xy_hash: int,
	min_z: int,
	max_z: int,
	origin: Vector3,
	query_radius: float,
	called_tokens: Dictionary,
	targets: Array,
	dead_tokens: Array,
	plan_buckets: Array,
	record_plan: bool,
	dense_slot_target: int
) -> bool:
	var keep_recording: bool = record_plan
	var active_dense_target: int = dense_slot_target
	for cell_z in range(min_z, max_z + 1):
		var bucket: Variant = _grid.get(xy_hash ^ (cell_z * HASH_PRIME_Z), null)
		if bucket == null:
			continue
		if keep_recording:
			if plan_buckets.size() < MAX_PLAN_BUCKETS:
				plan_buckets.append(bucket)
			else:
				keep_recording = false
				active_dense_target = 0
				plan_buckets.clear()
				if dense_slot_target != 0:
					_clear_slot_dense_indices(dense_slot_target == 1)
		_collect_cell_targets(bucket, origin, query_radius, called_tokens, targets, dead_tokens, active_dense_target)
	return keep_recording

## 遍历查询包围盒覆盖的全部空间格网桶并收集命中目标
func _collect_grid_box_targets(
	origin: Vector3,
	query_radius: float,
	called_tokens: Dictionary,
	targets: Array,
	dead_tokens: Array
) -> void:
	var min_cell: Vector3i = _compute_cell_bound(origin, -query_radius)
	var max_cell: Vector3i = _compute_cell_bound(origin, query_radius)
	if _plan_alpha_epoch == _topology_epoch and min_cell == _plan_alpha_min_cell and max_cell == _plan_alpha_max_cell:
		_replay_cached_slot(true, origin, query_radius, called_tokens, targets, dead_tokens)
		return
	if _plan_beta_epoch == _topology_epoch and min_cell == _plan_beta_min_cell and max_cell == _plan_beta_max_cell:
		_replay_cached_slot(false, origin, query_radius, called_tokens, targets, dead_tokens)
		return

	var record_plan: bool = _should_record_box_plan(min_cell, max_cell)
	var write_to_alpha: bool = not _plan_most_recent_alpha
	var plan_buckets: Array = _plan_alpha_buckets if write_to_alpha else _plan_beta_buckets
	var dense_slot_target: int = (1 if write_to_alpha else 2) if (record_plan and _spatial_reentrancy == 1) else 0
	if record_plan:
		# 先复位被替换槽位代际与去重索引，防止超过 MAX_PLAN_BUCKETS 中途放弃录制后残留旧盒命中空桶列表
		if write_to_alpha:
			_plan_alpha_epoch = 0
		else:
			_plan_beta_epoch = 0
		_clear_slot_dense_indices(write_to_alpha)
		plan_buckets.clear()

	if not _grid.is_empty():
		for cell_x in range(min_cell.x, max_cell.x + 1):
			var x_hash: int = cell_x * HASH_PRIME_X
			for cell_y in range(min_cell.y, max_cell.y + 1):
				var keep_recording: bool = _scan_grid_z_span(
					x_hash ^ (cell_y * HASH_PRIME_Y),
					min_cell.z,
					max_cell.z,
					origin,
					query_radius,
					called_tokens,
					targets,
					dead_tokens,
					plan_buckets,
					record_plan,
					dense_slot_target
				)
				if not keep_recording and record_plan:
					record_plan = false
					dense_slot_target = 0

	if record_plan:
		if write_to_alpha:
			_plan_alpha_min_cell = min_cell
			_plan_alpha_max_cell = max_cell
			_plan_alpha_epoch = _topology_epoch
			_plan_alpha_token_epoch = _membership_epoch if dense_slot_target == 1 else 0
			_plan_most_recent_alpha = true
		else:
			_plan_beta_min_cell = min_cell
			_plan_beta_max_cell = max_cell
			_plan_beta_epoch = _topology_epoch
			_plan_beta_token_epoch = _membership_epoch if dense_slot_target == 2 else 0
			_plan_most_recent_alpha = false

## 逐一调用已筛选的空间目标回调并返回实际触发数量
func _invoke_spatial_targets(targets: Array, packet: EventPacket) -> int:
	var dispatched: int = 0
	for raw_callback in targets:
		var callback: Callable = raw_callback as Callable
		if callback.is_valid():
			callback.call(packet)
			dispatched += 1
	return dispatched

## 空间事件派发：小基数连续数组直扫 / 大基数单元格粗裁剪 → 欧氏距离平方精确过滤（Inv-EB2-2）→ token_id 去重与失效监听器清理
func dispatch_spatial(spatial_position: Vector3, radius: float, packet: EventPacket) -> int:
	if _dense_tokens.is_empty():
		return 0
	# 半径钳制：防御性上限，防止异常半径触发超大范围立方遍历冻结总线
	var clamped_radius: float = minf(maxf(0.0, radius), _max_dispatch_radius)

	var previous_reentrancy: int = _spatial_reentrancy
	_spatial_reentrancy += 1
	var should_use_scratch: bool = (_spatial_reentrancy == 1)
	var targets: Array = _targets_scratch if should_use_scratch else []
	var dead_tokens: Array = _dead_tokens_scratch if should_use_scratch else []
	targets.clear()
	dead_tokens.clear()

	if _dense_tokens.size() <= SMALL_LINEAR_THRESHOLD:
		_collect_linear_targets(spatial_position, clamped_radius, targets, dead_tokens)
	else:
		var called_tokens: Dictionary = _called_scratch if should_use_scratch else {}
		called_tokens.clear()
		_collect_grid_box_targets(spatial_position, clamped_radius, called_tokens, targets, dead_tokens)
		if should_use_scratch:
			called_tokens.clear()

	# 派发快照已在独立 targets 中，回调内增删订阅不影响本轮遍历（Inv-EB2-7 契约对齐）
	var dispatched: int = _invoke_spatial_targets(targets, packet)

	if not dead_tokens.is_empty():
		for dead_id in dead_tokens:
			unregister_listener(dead_id)

	if should_use_scratch:
		targets.clear()
		dead_tokens.clear()
	_spatial_reentrancy = previous_reentrancy
	return dispatched

## 便捷入口：按事件包自身空间头派发
func dispatch_packet(packet: EventPacket) -> int:
	if packet == null or not packet.is_spatial:
		return 0
	return dispatch_spatial(packet.world_position, packet.effect_radius, packet)

## 单元格尺寸只读访问器（供核心/遥测读取，避免跨类访问私有字段）
func get_cell_size() -> float:
	return _cell_size

## 获取当前注册的空间监听器总数（供遥测与测试断言）
func get_listener_count() -> int:
	return _dense_tokens.size()

## 清空空间哈希网格与所有临时池（供测试隔离与实例复位）
func clear() -> void:
	_grid = {}
	_clear_plan_slot_caches()
	_invalidate_topology()
	_invalidate_membership()
	_token_to_dense = {}
	_dense_tokens.clear()
	_dense_positions.clear()
	_dense_radii.clear()
	_dense_callbacks.clear()
	_called_scratch = {}
	_targets_scratch.clear()
	_dead_tokens_scratch.clear()
	_free_cell_buckets.clear()
	_spatial_reentrancy = 0
