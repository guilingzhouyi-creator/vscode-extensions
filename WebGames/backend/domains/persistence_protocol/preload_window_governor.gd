# ==============================================================================
# 模块归属: 业务领域层 (Domains · 治理、权限与持久化集群 (Governance & Persistence))
# 文件路径: res://backend/domains/persistence_protocol/preload_window_governor.gd
# 架构定位: Spatial & Scene Preload Window Governor
# 依赖与触发: 上游: SpatialMovement, ViewRouter | 下游: GameConfig, BoundedResourceCache
# 职责说明: 动态预加载滑动窗口管理器：基于玩家所在场景与空间坐标计算有限预加载范围，
#           禁止一次性无界全量读取整个世界，配合 BoundedResourceCache 实现内存与 IO
#           有界控制。
# 退出语义与设计依据: 双域储存架构有限预加载窗口与流式拉取规范
# ==============================================================================

## PreloadWindowGovernor：Spatial & Scene Preload Window Governor
class_name PreloadWindowGovernor extends RefCounted

const DEFAULT_WINDOW_RADIUS: float = 100.0

static var _instance: RefCounted = null

var _current_position: Vector2 = Vector2.ZERO
var _current_scene_id: String = ""
var _window_radius: float = DEFAULT_WINDOW_RADIUS

## 获取单例全局静态唯一实例
static func get_instance() -> RefCounted:
	if _instance == null:
		_instance = PreloadWindowGovernor.new()
	return _instance

func _init() -> void:
	_current_position = Vector2.ZERO
	_current_scene_id = ""
	_window_radius = GameConfig.get_float("infrastructure.storage", "auxiliary/preload_window/radius_meters", DEFAULT_WINDOW_RADIUS)

## 更新当前焦点位置与场景
func update_focus(position: Vector2, scene_id: String) -> void:
	_current_position = position
	_current_scene_id = scene_id
	_window_radius = GameConfig.get_float("infrastructure.storage", "auxiliary/preload_window/radius_meters", DEFAULT_WINDOW_RADIUS)

## 获取当前滑动窗口半径
func get_window_radius() -> float:
	return _window_radius

## 判定目标资源是否落在当前预加载窗口内
func is_within_window(target_position: Vector2, target_scene_id: String) -> bool:
	if not _current_scene_id.is_empty() and not target_scene_id.is_empty():
		if _current_scene_id != target_scene_id:
			return false
	var distance := _current_position.distance_to(target_position)
	return distance <= _window_radius

## 批量过滤出落在窗口内部的候选资源列表
func filter_candidates(candidates: Array) -> Array:
	var filtered: Array = []
	for raw_candidate in candidates:
		if not raw_candidate is Dictionary:
			continue
		var candidate_payload: Dictionary = raw_candidate
		var candidate_position: Vector2 = candidate_payload.get("position", _current_position)
		var candidate_scene_id: String = String(candidate_payload.get("scene_id", _current_scene_id))
		if is_within_window(candidate_position, candidate_scene_id):
			filtered.append(candidate_payload)
	return filtered

## 获取当前窗口运行摘要
func get_summary() -> Dictionary:
	return {
		"position": _current_position,
		"scene_id": _current_scene_id,
		"radius": _window_radius
	}

## 重置预加载滑动窗口控制器单例，恢复测试初始状态
static func reset_for_tests() -> void:
	_instance = null
