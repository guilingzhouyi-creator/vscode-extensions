# ==============================================================================
# 模块归属: 业务领域层 (Domains · 实体、物品与世界状态集群 (Entity & World State))
# 文件路径: res://backend/domains/world_state/world_instance.gd
# 架构定位: Domain Logic Component
# 依赖与触发: 上游: GameBootstrap, WorldGateway, 业务调度器 | 下游: world_navigation | 配置:
# config/domains/world_state.json | 信号: EventBus 领域广播
# 职责说明: 世界数据与角色数据隔离容器：世界时间单调推进、世界持续状态保留、 历史影响片段只增不改。角色死亡不得回退本实例；新角色重新进入 已被影响的同一世界。配置由
# config/domains/world.json 驱动。
# 退出语义与设计依据: 业务领域第一性原理与卡拉尔架构解耦契约
# ==============================================================================

## WorldInstance：Domain Logic Component
class_name WorldInstance extends RefCounted

var world_id: String = ""
var world_time: Dictionary = {"tick": 0, "day": 1, "month": 1, "year": 1}
var world_state: Dictionary = {}
var history_fragments: Array[Dictionary] = []

func _init(initial_world_id: String = "") -> void:
	world_id = initial_world_id

## 世界时间推进（单调递增，死亡不重置；tick 每 ticks_per_day 联动 day）。
## 契约：旧档缺字段按默认归一化补齐，tick/day/month/year 不允许负值或倒退。
func advance_world_time(units: int = 1) -> void:
	if units <= 0:
		return
	_normalize_world_time()
	var ticks_per_day: int = maxi(1, GameConfig.get_int("domains.world", "continuity/ticks_per_day", 20))
	var total_ticks: int = int(world_time.get("tick", 0)) + units
	world_time["tick"] = total_ticks
	@warning_ignore("integer_division")
	var new_days: int = total_ticks / ticks_per_day
	var old_days: int = int(world_time.get("day", 1)) - 1
	if new_days > old_days:
		world_time["day"] = old_days + 1 + (new_days - old_days)
	EventBusCore.get_instance().emit_domain_event("world.time_advanced", {"category_key": "travel", "args": [units], "summary": {"world_id": world_id, "tick": world_time["tick"], "day": world_time["day"]}})

## 旧档缺字段归一化：tick/day/month/year 缺失或为负值时按默认补齐（不信任旧档字典结构）
func _normalize_world_time() -> void:
	var defaults := {"tick": 0, "day": 1, "month": 1, "year": 1}
	for key in defaults:
		var field_value: int = int(world_time.get(key, defaults[key]))
		if field_value < 0:
			field_value = defaults[key]
		world_time[key] = field_value

## 追加历史影响片段（只增不改 + 有界回收，防无限增长）
func append_history_fragment(fragment: Dictionary) -> void:
	if fragment.is_empty():
		return
	history_fragments.append(fragment)
	var max_fragments: int = maxi(1, GameConfig.get_int("domains.world", "continuity/max_history_fragments", 64))
	while history_fragments.size() > max_fragments:
		history_fragments.pop_front()

## 序列化当前实体或对象状态为字典结构
func serialize() -> Dictionary:
	return {"world_id": world_id, "world_time": world_time.duplicate(), "world_state": world_state.duplicate(), "history_fragments": history_fragments.duplicate()}

## 从字典结构反序列化恢复实体或对象状态
static func deserialize(serialized_payload: Dictionary) -> WorldInstance:
	var instance := WorldInstance.new(String(serialized_payload.get("world_id", "")))
	instance.world_time = serialized_payload.get("world_time", instance.world_time)
	instance.world_state = serialized_payload.get("world_state", {})
	instance.history_fragments.clear()
	var raw_fragments: Variant = serialized_payload.get("history_fragments", [])
	if raw_fragments is Array:
		for fragment_entry in raw_fragments:
			if fragment_entry is Dictionary:
				instance.history_fragments.append(fragment_entry)
	return instance
