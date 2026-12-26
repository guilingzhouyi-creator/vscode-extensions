# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/spatial_movement/movement_vector_bridge_solver.gd
# 架构定位: Headless Discrete Solver / Numerical Calculator
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: world_navigation | 配置:
# config/domains/spatial_movement.json | 信号: EventBus 领域广播
# 职责说明: 将文字方位动词解析为连续物理速度向量，计算地形阻抗与负重衰减 优化: 引入 DirectionAliasIndex 静态倒排映射缓存与结构化参数，消除热路径高频配置读与循环比对
# 退出语义与设计依据: 业务域第一性原理 / 架构设计规范
# ==============================================================================

## MovementVectorBridgeSolver：Headless Discrete Solver / Numerical Calculator
class_name MovementVectorBridgeSolver
extends RefCounted

const DEFAULT_AGILITY_REFERENCE: float = 10.0
const DEFAULT_AGILITY_FACTOR_PER_POINT: float = 0.005
const DEFAULT_AGILITY_FACTOR_FLOOR: float = 0.5
const DEFAULT_LOAD_THRESHOLD_KG: float = 30.0
const DEFAULT_LOAD_EXCESS_DIVISOR: float = 100.0
const DEFAULT_LOAD_PENALTY_FLOOR: float = 0.2
const DEFAULT_IMPEDANCE_FLOOR: float = 0.1
const DEFAULT_FACING_THRESHOLD_SQUARED: float = 0.0001

## 结构化缓存：移动核心参数
class MovementParams extends RefCounted:
	var agility_reference: float = MovementVectorBridgeSolver.DEFAULT_AGILITY_REFERENCE
	var agility_factor_per_point: float = MovementVectorBridgeSolver.DEFAULT_AGILITY_FACTOR_PER_POINT
	var agility_factor_min: float = MovementVectorBridgeSolver.DEFAULT_AGILITY_FACTOR_FLOOR
	var load_threshold: float = MovementVectorBridgeSolver.DEFAULT_LOAD_THRESHOLD_KG
	var load_divisor: float = MovementVectorBridgeSolver.DEFAULT_LOAD_EXCESS_DIVISOR
	var load_penalty_min: float = MovementVectorBridgeSolver.DEFAULT_LOAD_PENALTY_FLOOR
	var impedance_floor: float = MovementVectorBridgeSolver.DEFAULT_IMPEDANCE_FLOOR
	var facing_threshold_squared: float = MovementVectorBridgeSolver.DEFAULT_FACING_THRESHOLD_SQUARED

static var _alias_table: Dictionary = {}
static var _cached_movement_parameters: MovementParams = null
## 缓存构建时的配置热重载版本（版本变更时重建缓存）
static var _cached_config_version: int = -1

## 缓存新鲜度守卫：未构建或配置热重载版本推进时触发重建
static func _ensure_cache_fresh() -> void:
	if _cached_movement_parameters == null or _cached_config_version != GameConfig.config_reload_version():
		init_or_rebuild_cache()

## 预编译倒排索引表与结构化参数（启动首用或配置热重载版本推进时触发）
static func init_or_rebuild_cache() -> void:
	var aliases: Dictionary = GameConfig.get_dict(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/direction_aliases", {})
	var table: Dictionary = {}
	for direction_key in aliases:
		var raw_alias: Variant = aliases[direction_key]
		if raw_alias is Array:
			var direction_vector := _map_direction_key_to_vector(str(direction_key))
			_register_aliases_for_vector(table, raw_alias as Array, direction_vector)

	# 默认方向回退保障（配置缺失时零退化）
	var fallback_map := {
		"NORTH": Vector2(0, -1), "N": Vector2(0, -1), "北": Vector2(0, -1),
		"SOUTH": Vector2(0, 1), "S": Vector2(0, 1), "南": Vector2(0, 1),
		"EAST": Vector2(1, 0), "E": Vector2(1, 0), "东": Vector2(1, 0),
		"WEST": Vector2(-1, 0), "W": Vector2(-1, 0), "西": Vector2(-1, 0),
		"NORTHEAST": Vector2(1, -1).normalized(), "NE": Vector2(1, -1).normalized(), "东北": Vector2(1, -1).normalized(),
		"NORTHWEST": Vector2(-1, -1).normalized(), "NW": Vector2(-1, -1).normalized(), "西北": Vector2(-1, -1).normalized(),
		"SOUTHEAST": Vector2(1, 1).normalized(), "SE": Vector2(1, 1).normalized(), "东南": Vector2(1, 1).normalized(),
		"SOUTHWEST": Vector2(-1, 1).normalized(), "SW": Vector2(-1, 1).normalized(), "西南": Vector2(-1, 1).normalized()
	}
	for fallback_key in fallback_map:
		if not table.has(fallback_key):
			table[fallback_key] = fallback_map[fallback_key]

	_alias_table = table

	var movement_parameters := MovementParams.new()
	movement_parameters.agility_reference = GameConfig.get_float(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/agi_reference_stat", DEFAULT_AGILITY_REFERENCE)
	movement_parameters.agility_factor_per_point = GameConfig.get_float(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/agi_factor_per_point", DEFAULT_AGILITY_FACTOR_PER_POINT)
	movement_parameters.agility_factor_min = GameConfig.get_float(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/agi_factor_min", DEFAULT_AGILITY_FACTOR_FLOOR)
	movement_parameters.load_threshold = GameConfig.get_float(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/load_threshold_kg", DEFAULT_LOAD_THRESHOLD_KG)
	movement_parameters.load_divisor = GameConfig.get_float(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/load_excess_divisor", DEFAULT_LOAD_EXCESS_DIVISOR)
	movement_parameters.load_penalty_min = GameConfig.get_float(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/load_penalty_min", DEFAULT_LOAD_PENALTY_FLOOR)
	movement_parameters.impedance_floor = GameConfig.get_float(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/impedance_floor", DEFAULT_IMPEDANCE_FLOOR)
	movement_parameters.facing_threshold_squared = GameConfig.get_float(GameConfigTables.DOMAINS_SPATIAL_MOVEMENT, "movement/facing_threshold_sq", DEFAULT_FACING_THRESHOLD_SQUARED)
	_cached_movement_parameters = movement_parameters
	_cached_config_version = GameConfig.config_reload_version()

## 将指定方向向量的一组别名标准化后登记到方向倒排表
static func _register_aliases_for_vector(table: Dictionary, raw_aliases: Array, direction_vector: Vector2) -> void:
	for alias in raw_aliases:
		var key := str(alias).strip_edges().to_upper()
		table[key] = direction_vector

## 方向键到向量映射
static func _map_direction_key_to_vector(direction_key: String) -> Vector2:
	match direction_key.to_lower():
		"north": return Vector2(0, -1)
		"south": return Vector2(0, 1)
		"east": return Vector2(1, 0)
		"west": return Vector2(-1, 0)
		"northeast": return Vector2(1, -1).normalized()
		"northwest": return Vector2(-1, -1).normalized()
		"southeast": return Vector2(1, 1).normalized()
		"southwest": return Vector2(-1, 1).normalized()
		_: return Vector2.ZERO

## 文字方位解析：基于倒排散列索引 O(1) 检索，乘距离得位移向量
static func translate_text_step_to_vector(verb_direction: String, distance_meters: float) -> Vector2:
	_ensure_cache_fresh()
	var key := verb_direction.strip_edges().to_upper()
	var direction_vector: Vector2 = _alias_table.get(key, Vector2.ZERO)
	return direction_vector * distance_meters

## 有效速度：敏捷因子（下限钳制）× 负重衰减（超阈线性下降）× 地形阻抗（下限地板）
## 经结构化参数缓存读取，无重复配置字典查寻
static func calculate_effective_speed(
	base_speed: float,
	agility_stat: float,
	total_load_kg: float,
	terrain_impedance_multiplier: float = 1.0
) -> float:
	_ensure_cache_fresh()
	var cached_parameters := _cached_movement_parameters
	var agility_factor := 1.0 + (agility_stat - cached_parameters.agility_reference) * cached_parameters.agility_factor_per_point
	agility_factor = maxf(cached_parameters.agility_factor_min, agility_factor)

	var load_penalty := 1.0
	if total_load_kg > cached_parameters.load_threshold:
		var excess := total_load_kg - cached_parameters.load_threshold
		load_penalty = maxf(cached_parameters.load_penalty_min, 1.0 - (excess / cached_parameters.load_divisor))

	var safe_impedance := maxf(cached_parameters.impedance_floor, terrain_impedance_multiplier)
	return (base_speed * agility_factor * load_penalty) / safe_impedance

## 位移应用：累加坐标并越过阈值时更新朝向
static func apply_displacement(
	location: SpatialLocationEntity,
	delta_vector: Vector2
) -> Vector2:
	location.local_coordinates += delta_vector
	_ensure_cache_fresh()
	if delta_vector.length_squared() > _cached_movement_parameters.facing_threshold_squared:
		location.orientation_facing = delta_vector.normalized()
	return location.local_coordinates
